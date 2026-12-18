//! Persist only the shared lobby. Never expose arbitrary conversations in public history.
use anyhow::{Result, ensure};
use im_common::config::CONFIG;
use rbatis::RBatis;
use serde::Deserialize;
use serde_json::{Value, json};

pub const ROOM: &str = "00000000-0000-4000-8000-000000000001";
const TITLE: &str = "IM Public Lobby";

pub async fn initialize(rb: &RBatis) -> Result<()> {
    let suffix = if CONFIG.storage == "tidb" {
        "ON DUPLICATE KEY UPDATE id=id"
    } else {
        "ON CONFLICT (id) DO NOTHING"
    };
    rb.exec(
        &format!(
            "INSERT INTO conversation(id,type,name) VALUES ('{ROOM}','group','{TITLE}') {suffix}"
        ),
        vec![],
    )
    .await?;
    let found: Option<String> = rb.exec_decode(&format!("SELECT name FROM conversation WHERE id='{ROOM}' AND type='group' AND creator_id IS NULL"), vec![]).await?;
    ensure!(
        found.as_deref() == Some(TITLE),
        "reserved public room ID is in use"
    );
    Ok(())
}

#[derive(Deserialize)]
struct Record {
    mid: String,
    sender: Option<String>,
    username: Option<String>,
    body: String,
    sent: String,
}

pub async fn page(rb: &RBatis, before: i64, after: i64, count: usize) -> Result<Vec<Value>> {
    read(rb, ROOM, before, after, count).await
}

pub async fn read(
    rb: &RBatis,
    room: &str,
    before: i64,
    after: i64,
    count: usize,
) -> Result<Vec<Value>> {
    // All interpolated boundaries are parsed integers. The body and sender are bound at insert.
    let columns = if CONFIG.storage == "tidb" {
        "CAST(m.id AS CHAR) AS mid,m.sender_id AS sender,CAST(m.content AS CHAR CHARACTER SET utf8mb4) AS body,CAST(FLOOR(UNIX_TIMESTAMP(m.created_at)*1000) AS CHAR) AS sent"
    } else {
        "m.id::text AS mid,m.sender_id::text AS sender,m.content::text AS body,FLOOR(EXTRACT(EPOCH FROM m.created_at)*1000)::bigint::text AS sent"
    };
    let order = if after > 0 { "ASC" } else { "DESC" };
    let sql = format!(
        "SELECT {columns},u.username FROM message m LEFT JOIN users u ON u.id=m.sender_id WHERE m.conversation_id='{room}' AND m.id<{before} AND m.id>{after} ORDER BY m.id {order} LIMIT {count}"
    );
    let mut rows: Vec<Record> = rb.exec_decode(&sql, vec![]).await?;
    if after == 0 {
        rows.reverse();
    }
    rows.into_iter().map(|r| {
        let content: Value=serde_json::from_str(&r.body)?;
        Ok(json!({"id":r.mid,"sender_id":r.sender,"sender_name":if content["assistant"]==true {"本地助手".to_string()} else {r.username.unwrap_or_else(||"已注销用户".into())},"conversation_id":room,"type":"text","content":content,"timestamp":r.sent.parse::<i64>()?}))
    }).collect()
}

pub async fn append(rb: &RBatis, sender: &str, content: &Value) -> Result<Value> {
    write(rb, ROOM, Some(sender), content).await
}

pub async fn write(
    rb: &RBatis,
    room: &str,
    sender: Option<&str>,
    content: &Value,
) -> Result<Value> {
    let args = vec![
        sender
            .map(|s| rbs::Value::String(s.into()))
            .unwrap_or(rbs::Value::Null),
        rbs::Value::String(content.to_string()),
    ];
    let id: i64 = if CONFIG.storage == "tidb" {
        let result = rb.exec(&format!("INSERT INTO message(conversation_id,sender_id,type,content) VALUES ('{room}',?,'text',?)"),args).await?;
        result.last_insert_id.to_string().parse()?
    } else {
        rb.exec_decode(&format!("INSERT INTO message(conversation_id,sender_id,type,content) VALUES ('{room}',CAST(? AS text)::uuid,'text',CAST(? AS text)::jsonb) RETURNING id"),args).await?
    };
    ensure!(id > 0 && id < i64::MAX, "missing insert identifier");
    read(rb, room, id + 1, id - 1, 1)
        .await?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("missing saved message"))
}
