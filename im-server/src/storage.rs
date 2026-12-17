use anyhow::{Result, ensure};
use im_common::config::CONFIG;
use rbatis::RBatis;
use rbdc_mysql::MysqlDriver;
#[cfg(feature = "legacy")]
use rbdc_pg::PgDriver;

pub async fn connect() -> Result<RBatis> {
    let rb = RBatis::new();
    let url = &CONFIG.db.url;
    match CONFIG.storage.as_str() {
        #[cfg(feature = "legacy")]
        "postgres" => {
            ensure!(
                url.starts_with("postgres://") || url.starts_with("postgresql://"),
                "expected PostgreSQL URL"
            );
            rb.link(PgDriver {}, url).await?;
        }
        "tidb" => {
            ensure!(url.starts_with("mysql://"), "TiDB requires a mysql:// URL");
            rb.link(MysqlDriver {}, url).await?;
            // Refuse accidental fallback to a generic MySQL server.
            rb.query("SELECT TIDB_VERSION()", vec![]).await?;
        }
        _ => anyhow::bail!("unsupported storage profile"),
    }
    rb.query(
        "SELECT id, username, password, status, created_at, updated_at FROM users LIMIT 0",
        vec![],
    )
    .await?;
    Ok(rb)
}
