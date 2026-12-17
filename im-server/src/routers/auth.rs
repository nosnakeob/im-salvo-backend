// 用户认证相关的路由处理器

use crate::models::resp::*;
use crate::models::user::User;
use bcrypt::{DEFAULT_COST, hash, verify};
use im_common::{config::CONFIG, jwt::JwtClaims};
use jsonwebtoken::EncodingKey;
use rbatis::RBatis;
use salvo::oapi::extract::JsonBody;
use salvo::prelude::*;
use serde_json::{Value, json};
use time::Duration;

/// 用户注册端点
///
/// # 参数
/// * `json` - 包含用户注册信息的 JSON 数据
/// * `depot` - Salvo 依赖注入容器
///
/// # 返回值
/// 注册成功返回空响应，失败返回错误信息
#[endpoint]
pub async fn register(json: JsonBody<User>, depot: &mut Depot) -> ApiResponse<()> {
    // 从依赖容器中获取数据库连接
    let rb = depot.obtain_mut::<RBatis>().unwrap();

    let mut register_user = json.into_inner();

    register_user.username = register_user.username.trim().to_owned();
    if register_user.username.chars().count() > 50 || register_user.password.len() > 72 {
        return ApiResponse::error(400, "用户名限 50 字，密码限 72 字节");
    }
    if register_user.password.trim().is_empty() || register_user.username.trim().is_empty() {
        return ApiResponse::error(400, "用户名和密码不能为空");
    }
    let Ok(existing) = User::select_by_name(rb, &register_user.username).await else {
        return ApiResponse::error(503, "数据库不可用");
    };
    if existing.is_some() {
        return ApiResponse::error(409, "用户名已存在");
    }
    let Ok(Ok(password)) =
        tokio::task::spawn_blocking(move || hash(register_user.password, DEFAULT_COST)).await
    else {
        return ApiResponse::error(500, "注册失败");
    };
    register_user.password = password;
    register_user.id = Some(rbatis::rbdc::Uuid::new());
    register_user.status = None;
    register_user.created_at = None;
    register_user.updated_at = None;
    if User::insert(rb, &register_user).await.is_err() {
        return ApiResponse::error(500, "注册写入失败");
    }

    ().api_response()
}

/// 用户登录端点
///
/// # 参数
/// * `json` - 包含用户名和密码的登录信息
/// * `depot` - Salvo 依赖注入容器
///
/// # 返回值
/// 登录成功返回包含 JWT token 的响应，失败返回错误信息
#[endpoint]
pub async fn login(json: JsonBody<User>, depot: &Depot) -> ApiResponse<Value> {
    // 从依赖容器中获取数据库连接
    let rb = depot.obtain::<RBatis>().unwrap();

    let login_user = json.into_inner();

    // 根据用户名查询用户信息
    let user = match User::select_by_name(rb, login_user.username.trim()).await {
        Ok(Some(user)) => user,
        Ok(None) => {
            return ApiResponse::error(401, "用户名或密码错误");
        }
        Err(_) => {
            return ApiResponse::error(503, "用户查询失败");
        }
    };

    // 验证密码是否正确
    if login_user.password.len() > 72
        || !matches!(
            tokio::task::spawn_blocking(move || verify(login_user.password, &user.password)).await,
            Ok(Ok(true))
        )
    {
        return ApiResponse::error(401, "用户名或密码错误");
    }

    // 创建 JWT 声明，使用配置中的有效期
    let Some(id) = user.id else {
        return ApiResponse::error(500, "用户数据不完整");
    };
    let claim = JwtClaims::new(id, Duration::seconds(CONFIG.jwt.expiry));

    // 生成 JWT token
    let Ok(token) = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claim,
        &EncodingKey::from_secret(CONFIG.jwt.secret.as_bytes()),
    ) else {
        return ApiResponse::error(500, "登录暂不可用");
    };

    // 返回包含 token 的响应
    json!({ "token": token }).api_response()
}
