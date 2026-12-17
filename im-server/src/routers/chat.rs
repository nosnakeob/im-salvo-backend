use crate::models::{msg::Message, resp::*};
use anyhow::Result;
#[cfg(feature = "legacy")]
use deadpool_redis::Pool;
#[cfg(feature = "legacy")]
use futures_util::StreamExt;
use futures_util::stream;
use im_common::jwt::JwtClaims;
#[cfg(feature = "legacy")]
use redis::{AsyncCommands, Client};
use salvo::oapi::extract::JsonBody;
use salvo::prelude::*;
use salvo::sse::{SseEvent, SseKeepAlive};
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

    async fn publish(&self, data: String) -> Result<()> {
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
pub async fn send(json: JsonBody<Message>, depot: &Depot) -> ApiResponse<()> {
    let mut msg = json.into_inner();
    msg.sender_id = Some(
        depot
            .jwt_auth_data::<JwtClaims>()
            .unwrap()
            .claims
            .id
            .clone(),
    );
    let room = depot.obtain::<Room>().unwrap();
    let Ok(payload) = serde_json::to_string(&msg) else {
        return ApiResponse::error(400, "消息格式错误");
    };
    match room.publish(payload).await {
        Ok(()) => ().api_response(),
        Err(_) => ApiResponse::error(503, "广播服务不可用"),
    }
}

fn event(data: String) -> Result<SseEvent, salvo::Error> {
    Ok(SseEvent::default().text(data))
}

#[endpoint]
pub async fn connect(res: &mut Response, depot: &Depot) -> Result<()> {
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
            SseKeepAlive::new(events).stream(res);
        }
        #[cfg(feature = "legacy")]
        Room::Redis(_, client) => {
            let mut ps = client.get_async_pubsub().await?;
            ps.subscribe(CHANNEL).await?;
            let events = ps
                .into_on_message()
                .filter_map(|msg| async move { msg.get_payload::<String>().ok().map(event) });
            SseKeepAlive::new(events).stream(res);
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
