// IM Salvo 后端服务主程序

#[macro_use]
extern crate rbatis;
#[macro_use]
extern crate tracing;

use crate::hoops::cors_hoop;
use anyhow::Result;
use im_common::config::CONFIG;
#[cfg(feature = "legacy")]
use im_common::utils::docker::DockerManager;
use routers::chat::Room;
mod lobby;
mod storage;
#[cfg(feature = "legacy")]
use redis::Client;
use salvo::prelude::*;
use salvo::server::ServerHandle;
use std::time::Duration;

// 模块声明
pub mod hoops; // 中间件和钩子
pub mod models; // 数据模型
pub mod routers; // 路由处理器

#[cfg(test)]
pub mod test; // 测试模块

/// TiDB runs independently of the legacy Docker Compose stack.
pub async fn build_salvo() -> Result<Service> {
    let rb = storage::connect().await?;
    lobby::initialize(&rb).await?;
    let room = if CONFIG.storage == "tidb" {
        Room::local()
    } else {
        #[cfg(not(feature = "legacy"))]
        anyhow::bail!("this binary requires APP_STORAGE=tidb");
        #[cfg(feature = "legacy")]
        {
            let url = CONFIG.redis.url.as_str();
            Room::Redis(
                deadpool_redis::Config::from_url(url).create_pool(None)?,
                Client::open(url)?,
            )
        }
    };
    Ok(Service::new(routers::root())
        .hoop(affix_state::inject(rb).inject(room))
        .hoop(cors_hoop()))
}

async fn shutdown_signal(handle: ServerHandle) {
    if tokio::signal::ctrl_c().await.is_ok() {
        info!("收到停机信号，正在优雅停止服务器...");
        handle.stop_graceful(Duration::from_secs(1));
    }
}

/// 程序主入口点
///
/// 初始化日志系统，构建服务，启动 HTTP 服务器
#[tokio::main]
async fn main() -> Result<()> {
    // 初始化日志系统，设置调试级别
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    info!("正在启动 IM Salvo 后端服务...");

    #[cfg(not(feature = "legacy"))]
    anyhow::ensure!(CONFIG.storage == "tidb", "set APP_STORAGE=tidb");
    // Only the PostgreSQL profile owns the legacy Compose lifecycle.
    #[cfg(feature = "legacy")]
    let _docker_manager = if CONFIG.storage == "postgres" {
        Some(DockerManager::new().await?)
    } else {
        None
    };

    // 构建 Salvo 服务
    let service = build_salvo().await?;

    // 创建 TCP 监听器并绑定到配置的地址
    let acceptor = TcpListener::new(&CONFIG.listen_addr).bind().await;
    info!("服务器监听地址: {}", CONFIG.listen_addr);

    let server = Server::new(acceptor);

    // 在后台任务中监听 Ctrl+C 信号以实现优雅停机
    tokio::spawn(shutdown_signal(server.handle()));

    info!("服务器启动成功！");
    info!("API 文档地址: http://{}/swagger-ui/", CONFIG.listen_addr);

    // 启动服务器并开始处理请求
    server.serve(service).await;

    info!("服务器已停止");

    Ok(())
}
