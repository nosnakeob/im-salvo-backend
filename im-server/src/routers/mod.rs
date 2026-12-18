use crate::hoops::auth_hoop;
use crate::models::resp::*;
use salvo::prelude::*;

mod assistant;
mod auth;
pub(crate) mod chat;
mod user;

#[endpoint]
pub async fn index() -> ApiResponse<&'static str> {
    "Hello, world!".api_response()
}

/// 构建路由
pub fn root() -> Router {
    let router = Router::new()
        .get(index)
        .push(
            Router::with_path("auth")
                .push(Router::with_path("register").post(auth::register))
                .push(Router::with_path("login").post(auth::login)),
        )
        .push(
            Router::new()
                .hoop(auth_hoop())
                .push(
                    Router::with_path("assistant")
                        .get(assistant::history)
                        .post(assistant::ask),
                )
                .push(Router::with_path("user").push(Router::with_path("status").get(user::status)))
                .push(
                    Router::with_path("chat")
                        .get(chat::connect)
                        .post(chat::send)
                        .push(Router::with_path("history").get(chat::history)), // 发送消息
                ),
        );

    let doc = OpenApi::new("IM Chat", env!("CARGO_PKG_VERSION")).merge_router(&router);

    router
        .unshift(doc.into_router("/api-doc/openapi.json"))
        .unshift(SwaggerUi::new("/api-doc/openapi.json").into_router("/swagger-ui"))
}
