use crate::models::resp::*;
use crate::models::user::User;
use im_common::jwt::JwtClaims;
use rbatis::RBatis;
use salvo::prelude::*;

#[endpoint]
pub async fn status(depot: &mut Depot) -> ApiResponse<User> {
    let rb = depot.obtain::<RBatis>().unwrap();
    let claims = &depot.jwt_auth_data::<JwtClaims>().unwrap().claims;

    match User::select_by_id(rb, &claims.id).await {
        Ok(Some(mut user)) => {
            user.password.clear();
            user.api_response()
        }
        Ok(None) => ApiResponse::error(404, "用户不存在"),
        Err(_) => ApiResponse::error(503, "用户查询失败"),
    }
}
