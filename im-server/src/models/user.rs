use im_codegen::base_entity;
use rbatis::rbdc::Uuid;
use salvo::oapi::ToSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone, ToSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum UserStatus {
    Online,
    Offline,
}

#[base_entity]
#[derive(Debug, Serialize, Deserialize, Clone, ToSchema)]
pub struct User {
    pub id: Option<Uuid>,
    pub username: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    pub status: Option<UserStatus>,
}
crud!(User {}, "users");
impl User {
    pub async fn select_by_id(rb: &rbatis::RBatis, id: &Uuid) -> anyhow::Result<Option<Self>> {
        Ok(Self::select_by_map(rb, rbs::value! {"id": id.clone()})
            .await?
            .pop())
    }
    pub async fn select_by_name(rb: &rbatis::RBatis, name: &str) -> anyhow::Result<Option<Self>> {
        Ok(Self::select_by_map(rb, rbs::value! {"username": name})
            .await?
            .pop())
    }
}

impl Default for User {
    fn default() -> Self {
        Self {
            id: None,
            username: "alice".to_string(),
            password: "alice123".to_string(),
            status: None,
            created_at: None,
            updated_at: None,
        }
    }
}
