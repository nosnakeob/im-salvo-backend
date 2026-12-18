use crate::lobby;
use crate::models::{msg::Message, resp::*};
use anyhow::Result;
#[cfg(feature = "legacy")]
use deadpool_redis::Pool;
use futures_util::StreamExt;
use futures_util::stream;
use im_common::jwt::JwtClaims;
use rbatis::RBatis;
#[cfg(feature = "legacy")]
use redis::{AsyncCommands, Client};
use salvo::oapi::extract::JsonBody;
use salvo::prelude::*;
use salvo::sse::{SseEvent, SseKeepAlive};
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};

#[cfg(feature = "legacy")]
const CHANNEL: &str = "global_room";

#[derive(Clone)]
pub enum Room {
    Local(broadcast::Sender<String>),
    #[cfg(feature = "legacy")]
    Redis(Pool, Client),
}

impl Room {
    pub fn local() -> Self {
        Self::Local(broadcast::channel(256).0)
    }

    pub(crate) async fn publish(&self, data: String) -> Result<()> {
        match self {
            Self::Local(tx) => {
                // No subscribers is a valid state, just like Redis PUBLISH.
                let _ = tx.send(data);
            }
            #[cfg(feature = "legacy")]
            Self::Redis(pool, _) => {
                let _: usize = pool.get().await?.publish(CHANNEL, data).await?;
            }
        }
        Ok(())
    }
}

#[endpoint]
pub async fn history(req: &mut Request, depot: &Depot) -> ApiResponse<Vec<Value>> {
    let cursor = |key| {
        req.query::<String>(key)
            .map(|v| v.parse::<i64>())
            .transpose()
    };
    let (Ok(before), Ok(after)) = (cursor("before"), cursor("after")) else {
        return ApiResponse::error(400, "游标无效");
    };
    if before.is_some() && after.is_some() || before.or(after).is_some_and(|v| v <= 0) {
        return ApiResponse::error(400, "游标无效");
    }
    match lobby::page(
        depot.obtain::<RBatis>().unwrap(),
        before.unwrap_or(i64::MAX),
        after.unwrap_or(0),
        50,
    )
    .await
    {
        Ok(rows) => rows.api_response(),
        Err(e) => {
            error!("history: {e}");
            ApiResponse::error(503, "消息加载失败")
        }
    }
}

#[endpoint]
pub async fn send(json: JsonBody<Message>, depot: &Depot) -> ApiResponse<Value> {
    let msg = json.into_inner();
    if !matches!(msg.r#type, crate::models::msg::MsgType::Text) {
        return ApiResponse::error(400, "当前仅支持文字消息");
    }
    let text = msg
        .content
        .as_str()
        .or_else(|| msg.content.get("text").and_then(Value::as_str))
        .unwrap_or("")
        .trim();
    if text.is_empty() || text.chars().count() > 2000 {
        return ApiResponse::error(400, "消息长度须为 1 至 2000 字");
    }
    let sender = &depot.jwt_auth_data::<JwtClaims>().unwrap().claims.id.0;
    let content = serde_json::json!({"text":text});
    let stored = match lobby::append(depot.obtain::<RBatis>().unwrap(), sender, &content).await {
        Ok(v) => v,
        Err(e) => {
            error!("save message: {e}");
            return ApiResponse::error(503, "消息写入失败");
        }
    };
    if depot
        .obtain::<Room>()
        .unwrap()
        .publish(stored.to_string())
        .await
        .is_err()
    {
        warn!("message committed but live broadcast unavailable");
    }
    stored.api_response()
}

fn event(data: String) -> Result<SseEvent, salvo::Error> {
    Ok(SseEvent::default().text(data))
}

#[endpoint]
pub async fn connect(res: &mut Response, depot: &Depot) -> Result<()> {
    let ready = stream::once(async { Ok::<_, salvo::Error>(SseEvent::default().comment("ready")) });
    let until = (depot.jwt_auth_data::<JwtClaims>().unwrap().claims.exp
        - time::OffsetDateTime::now_utc().unix_timestamp())
    .max(0) as u64;
    let expires = tokio::time::sleep(std::time::Duration::from_secs(until));
    match depot.obtain::<Room>().unwrap() {
        Room::Local(tx) => {
            let events = stream::unfold(tx.subscribe(), |mut rx| async move {
                let item = match rx.recv().await {
                    Ok(data) => event(data),
                    Err(RecvError::Closed) => return None,
                    Err(RecvError::Lagged(n)) => {
                        Ok(SseEvent::default().name("gap").text(n.to_string()))
                    }
                };
                Some((item, rx))
            });
            SseKeepAlive::new(ready.chain(events).take_until(expires)).stream(res);
        }
        #[cfg(feature = "legacy")]
        Room::Redis(_, client) => {
            let mut ps = client.get_async_pubsub().await?;
            ps.subscribe(CHANNEL).await?;
            let events = ps
                .into_on_message()
                .filter_map(|msg| async move { msg.get_payload::<String>().ok().map(event) });
            SseKeepAlive::new(ready.chain(events).take_until(expires)).stream(res);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn local_fanout() {
        let tx = broadcast::channel(256).0;
        let room = Room::Local(tx.clone());
        room.publish("no replay".into()).await.unwrap();
        let (mut a, mut b) = (tx.subscribe(), tx.subscribe());
        room.publish("中文消息".into()).await.unwrap();
        assert_eq!(a.try_recv().unwrap(), "中文消息");
        assert_eq!(b.try_recv().unwrap(), "中文消息");
    }
}
