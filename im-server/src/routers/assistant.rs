use super::chat::Room;
use crate::{lobby, models::resp::*};
use anyhow::{Context, Result, ensure};
use im_common::{config::CONFIG, jwt::JwtClaims};
use rbatis::RBatis;
use salvo::{
    oapi::extract::JsonBody,
    prelude::*,
    sse::{SseEvent, SseKeepAlive},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{
        Semaphore,
        mpsc::{self, Sender},
    },
};

static INFERENCE: Semaphore = Semaphore::const_new(1);
type Events = Sender<(&'static str, Value)>;

#[derive(Deserialize, ToSchema)]
pub struct Ask {
    text: String,
    public: bool,
}
#[derive(Deserialize)]
struct Prepared {
    prompt: String,
    args: Vec<String>,
}

async fn private_room(rb: &RBatis, uid: &str) -> Result<String> {
    // The authenticated UUID is the private conversation key. Never accept it from the request.
    ensure!(
        uid.len() == 36
            && uid != lobby::ROOM
            && uid.chars().all(|c| c.is_ascii_hexdigit() || c == '-'),
        "invalid user"
    );
    let suffix = if CONFIG.storage == "tidb" {
        "ON DUPLICATE KEY UPDATE id=id"
    } else {
        "ON CONFLICT (id) DO NOTHING"
    };
    rb.exec(&format!("INSERT INTO conversation(id,type,name,creator_id) VALUES ('{uid}','ai_chat','Local AI','{uid}') {suffix}"),vec![]).await?;
    let name:Option<String>=rb.exec_decode(&format!("SELECT name FROM conversation WHERE id='{uid}' AND creator_id='{uid}' AND type='ai_chat'"),vec![]).await?;
    ensure!(name.as_deref() == Some("Local AI"), "reserved ID conflict");
    Ok(uid.into())
}

#[endpoint]
pub async fn history(depot: &Depot) -> ApiResponse<Vec<Value>> {
    let rb = depot.obtain::<RBatis>().unwrap();
    let uid = &depot.jwt_auth_data::<JwtClaims>().unwrap().claims.id.0;
    if let Ok(room) = private_room(rb, uid).await
        && let Ok(rows) = lobby::read(rb, &room, i64::MAX, 0, 50).await
    {
        return rows.api_response();
    }
    ApiResponse::error(503, "无法加载助手会话")
}

async fn infer(turns: Value, tx: &Events) -> Result<String> {
    let mut prep = Command::new(env::var_os("IM_PREPARE").context("no adapter")?)
        .env("HF_HUB_OFFLINE", "1")
        .env_remove("HF_TOKEN")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    prep.stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&turns)?)
        .await?;
    let output = prep.wait_with_output().await?;
    ensure!(output.status.success(), "offline preparation failed");
    let prepared: Prepared = serde_json::from_slice(&output.stdout)?;
    ensure!(
        prepared.args.first().is_some_and(|v| v == "generate"),
        "invalid operation"
    );
    let mut child = Command::new(env::var_os("STRATA_BIN").context("no engine")?)
        .args(prepared.args)
        .kill_on_drop(true)
        .env_remove("HF_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(prepared.prompt.as_bytes())
        .await?;
    let mut stdout = child.stdout.take().unwrap();
    let mut data = Vec::new();
    let mut buf = [0; 512];
    let mut sent = 0;
    loop {
        let n = stdout.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        ensure!(data.len() < 65536, "oversize response");
        let end = match std::str::from_utf8(&data[sent..]) {
            Ok(_) => data.len(),
            Err(e) if e.error_len().is_none() => sent + e.valid_up_to(),
            Err(e) => return Err(e.into()),
        };
        if end > sent {
            tx.send(("delta", json!(std::str::from_utf8(&data[sent..end])?)))
                .await?;
            sent = end;
        }
    }
    ensure!(child.wait().await?.success(), "local generation failed");
    let answer = String::from_utf8(data)?.trim().to_string();
    ensure!(!answer.is_empty(), "empty response");
    Ok(answer)
}

// Keep complete question/answer pairs only. Never re-submit cancelled questions.
fn context(rows: &[Value], text: &str) -> Vec<Value> {
    let mut turns = Vec::new();
    let mut budget = 2000usize.saturating_sub(text.chars().count());
    for pair in rows.windows(2).rev() {
        let (question, answer) = (&pair[0], &pair[1]);
        if answer["content"]["assistant"] != true
            || question["content"]["assistant"] == true
            || answer["content"]["reply_to"] != question["id"]
        {
            continue;
        }
        let (Some(q), Some(a)) = (
            question["content"]["text"].as_str(),
            answer["content"]["text"].as_str(),
        ) else {
            continue;
        };
        let size = q.chars().count() + a.chars().count();
        if size > budget {
            break;
        }
        turns.push(json!({"assistant":true,"text":a}));
        turns.push(json!({"assistant":false,"text":q}));
        budget -= size;
    }
    turns.reverse();
    turns.push(json!({"assistant":false,"text":text}));
    turns
}

async fn run(rb: RBatis, room: Room, uid: String, req: Ask, tx: &Events) -> Result<()> {
    let _permit = INFERENCE.try_acquire().context("busy")?;
    let cid = if req.public {
        lobby::ROOM.into()
    } else {
        private_room(&rb, &uid).await?
    };
    let text = req.text.trim();
    let previous = if req.public {
        Vec::new()
    } else {
        lobby::read(&rb, &cid, i64::MAX, 0, 12).await?
    };
    let turns = context(&previous, text);
    let query = if req.public {
        format!("@AI {text}")
    } else {
        text.into()
    };
    let question = lobby::write(&rb, &cid, Some(&uid), &json!({"text":query})).await?;
    if req.public {
        let _ = room.publish(question.to_string()).await;
    }
    tx.send(("question", question.clone())).await?;
    let answer = tokio::select! {
        _=tx.closed()=>return Ok(()),
        out=tokio::time::timeout(Duration::from_secs(900),infer(json!(turns),tx))=>out??,
    };
    let saved = lobby::write(
        &rb,
        &cid,
        None,
        &json!({"assistant":true,"text":answer,"reply_to":question["id"]}),
    )
    .await?;
    if req.public {
        let _ = room.publish(saved.to_string()).await;
    }
    tx.send(("done", saved)).await?;
    Ok(())
}

#[endpoint]
pub async fn ask(json: JsonBody<Ask>, depot: &Depot, res: &mut Response) {
    let req = json.into_inner();
    let uid = depot
        .jwt_auth_data::<JwtClaims>()
        .unwrap()
        .claims
        .id
        .0
        .clone();
    let rb = depot.obtain::<RBatis>().unwrap().clone();
    let room = depot.obtain::<Room>().unwrap().clone();
    let (tx, rx) = mpsc::channel(32);
    tokio::spawn(async move {
        let error = if !(1..=1000).contains(&req.text.trim().chars().count()) {
            "请输入 1 至 1000 字"
        } else if ["IM_PREPARE", "STRATA_BIN"]
            .iter()
            .any(|k| !env::var_os(k).is_some_and(|p| std::path::Path::new(&p).is_file()))
        {
            "本地助手未配置，普通聊天仍然可用"
        } else {
            match run(rb, room, uid, req, &tx).await {
                Ok(()) => return,
                Err(e) if e.to_string() == "busy" => "本地模型忙，请稍后重试",
                Err(_) => "本地生成未完成，请检查模型缓存或稍后重试",
            }
        };
        let _ = tx.send(("error", json!(error))).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        let (event, value) = rx.recv().await?;
        Some((
            Ok::<_, salvo::Error>(SseEvent::default().name(event).text(value.to_string())),
            rx,
        ))
    });
    SseKeepAlive::new(stream).stream(res);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_incomplete_turns() {
        let rows = vec![
            json!({"id":"1","content":{"text":"first"}}),
            json!({"id":"2","content":{"text":"reply","assistant":true,"reply_to":"1"}}),
            json!({"id":"3","content":{"text":"cancelled"}}),
        ];
        let result = context(&rows, "next");
        assert_eq!(result.len(), 3);
        assert_eq!(result[0]["text"], "first");
        assert_eq!(result[1]["text"], "reply");
        assert_eq!(result[2]["text"], "next");
        assert_eq!(context(&rows, &"甲".repeat(1999)).len(), 1);
        assert_eq!(context(&[], "public").len(), 1);
    }
}
