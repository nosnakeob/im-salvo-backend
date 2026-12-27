use crate::{
    build_salvo,
    models::{msg::Message, resp::*, user::User},
};
use anyhow::Result;
use im_common::config::CONFIG;
use salvo::test::{ResponseExt, TestClient};
use serde_json::Value;

#[tokio::test]
async fn test_send_chat_message() -> Result<()> {
    let service = build_salvo().await?;

    let res: ApiResponse<Value> =
        TestClient::post(format!("http://{}/auth/login", CONFIG.listen_addr))
            .json(&User::default())
            .send(&service)
            .await
            .take_json()
            .await?;

    let response_data = res.into_result()?;
    let token = response_data.get("token").unwrap().as_str().unwrap();

    let msg = Message::default();

    let res: ApiResponse<Value> = TestClient::post(format!("http://{}/chat", CONFIG.listen_addr))
        .add_header("Authorization", format!("Bearer {}", token), true)
        .json(&msg)
        .send(&service)
        .await
        .take_json()
        .await?;

    let saved = res.into_result()?;
    let mid = saved["id"].as_str().unwrap().parse::<i64>()?;
    assert!(mid > 0);
    assert_eq!(saved["sender_name"], "alice");
    assert_eq!(saved["content"]["text"], "hahahi");
    let history: ApiResponse<Vec<Value>> = TestClient::get(format!(
        "http://{}/chat/history?before={}",
        CONFIG.listen_addr,
        mid + 1
    ))
    .add_header("Authorization", format!("Bearer {token}"), true)
    .send(&service)
    .await
    .take_json()
    .await?;
    assert_eq!(history.into_result()?.last(), Some(&saved));
    for bad in ["", "   ", &"字".repeat(2001)] {
        let invalid = Message {
            content: serde_json::json!({"text": bad}),
            ..Message::default()
        };
        let result = TestClient::post(format!("http://{}/chat", CONFIG.listen_addr))
            .add_header("Authorization", format!("Bearer {token}"), true)
            .json(&invalid)
            .send(&service)
            .await;
        assert_eq!(
            result.status_code,
            Some(salvo::http::StatusCode::BAD_REQUEST)
        );
    }

    Ok(())
}
