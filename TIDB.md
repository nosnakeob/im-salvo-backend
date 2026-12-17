# TiDB 独立部署与双向迁移

本分支基于 im-salvo-backend 的 3af636b。接口保持 Salvo HTTP + SSE，前端无需切换数据库驱动。TiDB 是 [PingCAP 自主设计研发的开源数据库](https://docs.pingcap.com/zh/tidb/stable/overview/)，可审阅[内核源码](https://github.com/pingcap/tidb/tree/v8.5.3)。本项目验证了自托管、可裁剪构建和数据可迁出。没有对操作系统、CPU、完整供应链或采购目录作认证结论。

## 运行边界

| 构建 | APP_STORAGE | 外部服务 | 消息路径 |
| --- | --- | --- | --- |
| --no-default-features | tidb | TiDB | 进程内有界广播 |
| 默认 | tidb | TiDB | 同上 |
| 默认 | postgres 或省略 | PostgreSQL 与 Redis | Redis 全局频道 |

独立版完全排除 rbdc-pg、redis 和 deadpool-redis。TiDB 通过 rbdc-mysql 连接，启动时执行 TIDB_VERSION() 和用户表结构探测。原 PostgreSQL 开发模式会自动管理 Compose，TiDB 模式不会。独立版仍依赖 Rust、Tokio、Salvo 等开源软件。数据库内核测试使用官方预编译包。

单机广播保留原项目全局聊天室语义，每个进程保留 256 条在途事件，慢订阅者会收到 gap 事件和丢失数量。公共聊天使用保留会话 00000000-0000-4000-8000-000000000001，文字消息先存入 message 表，前端通过 /chat/history 补拉。TiDB 模式不提供跨实例实时广播。首次启动将自动写入公共会话，必须先完成空库恢复。需要跨实例广播时使用原兼容环境。用户状态响应移除密码字段，发送者以登录身份为准。

## 本地复现

准备 Rust stable、Python 3.12、PyMySQL 1.1.2、psycopg 3.2.9 和 requests。测试用 TiDB 8.5.3 单节点 UniStore，只绑定本机端口，生产需独立规划 TiKV、PD、备份和权限。本机有 TiDB 二进制时可用以下命令启动全新开发实例，使用独立的空数据目录。

    tidb-server --store=unistore --path=./im-data --host=127.0.0.1 --advertise-address=127.0.0.1 --status-host=127.0.0.1

管理员在专用测试实例中确认外键和 CHECK 均开启。TiDB 8.5.3 默认可能关闭 CHECK，仅在独立测试实例执行 SET GLOBAL tidb_enable_check_constraint=ON 并重连。先创建 utf8mb4 空库，建表账号与运行账号分开。以下 PowerShell 示例假定 IM_TEST_DSN 由环境提供，格式为 mysql://用户:经百分号编码的口令@127.0.0.1:4000/库名。请勿提交真实配置或快照。

    $env:APP_STORAGE = "tidb"
    $env:APP_DB_URL = $env:IM_TEST_DSN
    $env:APP_JWT_SECRET = [Guid]::NewGuid().ToString("N")
    python script/transfer.py init
    cargo fetch --locked
    cargo build --locked --offline --no-default-features
    cargo tree --locked --offline --no-default-features
    cargo run --locked --offline --no-default-features

首次 fetch 需要联网或内部镜像。离线构建需要预备匹配平台的依赖缓存和工具链，源码包不含这些组件。测试密钥每次生成都会使已有令牌失效，长期运行请从密钥管理服务注入稳定随机值。迁移脚本面向本机或受保护隧道内的专用连接。

仅在隔离测试库导入 script/test-user.sql 中公开样例用户，或恢复原项目自带的完整样例库。执行以下命令，HTTP 冒烟脚本会启动独立端口并在结束时关闭进程。

    cargo test --locked --offline --no-default-features
    python script/smoke.py

## 迁移与回退

1. 停写，保留原库和原服务配置。快照含密码散列和业务内容，应在受控目录保存。小数据集全量读入内存，禁止用于在线增量复制。
2. 将 APP_DB_URL 指向 PostgreSQL 源库，执行 python script/transfer.py export ../snapshot.json。文件必须不存在。
3. 切至空 TiDB 库，依次执行 python script/transfer.py init、python script/transfer.py restore ../snapshot.json 和 python script/transfer.py verify ../snapshot.json。只在专用空库建表，DDL 部分失败时另建空库重试。恢复拒绝非空目标，事务中检查六表后才提交。
4. 启用 TiDB 版并回归接口。若尚未写入新数据，可直接切回原环境。已有新写入时先停写，从 TiDB 导出新快照，在新建空 PostgreSQL 库恢复并校验，再切换应用配置。目标结构只取 script/init_db.sql 中建表、类型、索引部分，跳过 DROP 和 DO 样例数据段。禁止对在用库直接执行原初始化文件。
5. UUID 在应用端生成并存为 CHAR(36)，时间统一为 UTC DATETIME(6)，JSONB 转 JSON，枚举使用列级 ENUM，消息自增键恢复后检查下一个 ID。核对大小写、尾空格、超大 JSON 数值和异常时间的兼容性。TiDB 不允许同列同时做好友排序 CHECK 和级联删除，删除用户前在事务内先删除关联 friendship 行。

## 2026-12-18 数据库适配阶段验收记录（前后端优化前）

- Windows x64，Rust 1.100.0，TiDB 8.5.3，PostgreSQL 16.2。TiDB 二进制包 SHA-256 为 cee71bf941aa36c5f9141cc37f51c63378374539a6eed5eaa6129c4ed7e8ebe4，与 TiUP 清单一致。
- 独立构建与默认构建分别连接 TiDB，同一组 11 项测试均通过。依赖树核对独立版仅含 rbdc-mysql 4.9.12 作为关系库驱动。PostgreSQL 兼容模式通过 10 项测试，未运行依赖 Redis 服务的聊天测试。
- HTTP 登录、状态脱敏、双 SSE 客户端接收中文消息通过。未运行浏览器前端、分布式容灾和性能压测。
- 原 PostgreSQL 样例增加一条文件和一条好友记录。用户 4、会话 2、消息 5、文件 1、成员 4、好友 1。迁入 TiDB、恢复至另一 TiDB 库、回迁 PostgreSQL 均通过逐字段比较，JSON 按解析值比较。两端下一个消息 ID 均为 6。
- 非空库恢复被拒绝。逆序好友和孤立会话成员分别被 TiDB 以 3819 和 1452 拒绝。
