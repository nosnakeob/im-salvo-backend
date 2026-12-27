# 简信与 Rust 本地推理联调

## 运行方式

对话进入 SvelteKit 同源接口，再由 Salvo 校验登录身份。Rust 后端调用 rust-llm-lab 的 im_prepare 示例。它复用 Catalog、models.toml、ChatContext 和 CUDA 引擎参数构造，离线查找 GGUF 权重、读取分词器配置并渲染对话模板。后端直接启动 RustingStrata 1.8.2，通过标准输入传入提示词，按标准输出分段返回 SSE。没有启用工具调用、文件读取工具或云端推理回退。模型是 Qwen，推理内核来自上游。

每次生成会启动独立进程并重新加载权重。单个 IM 后端同一时刻接受一个推理请求，忙时立即提示。取消或中断保留已写入的问题，不保存未完成的回答。停止生成与完成提交同时发生时，以已提交的记录为准。900 秒超时包含首次 CUDA 编译。未配置引擎时普通聊天室仍可使用。

## Windows 本地准备

在存放各仓库的同一父目录执行以下 PowerShell 命令。需要 Rust stable、Node.js 24、PowerShell 7.4 及可用的 TiDB。首次安装软件依赖和预取模型需要网络或已有缓存。权重、二进制文件、真实配置和构建缓存均不随包发布。脚本会从官方发布页获取固定版本引擎并核验 SHA-256，已有同版本程序时可以直接设置 STRATA_BIN 为其绝对路径。CUDA 版需要 NVIDIA 驱动与 NVRTC。

普通聊天室不需要模型。启用助手时，使用下面的独立副本构建适配器。补丁只添加 im_prepare 示例并公开模型的 tokenizer_repo 字段。若已有包含该示例的配套源码，可跳过克隆和应用补丁，直接进入该仓库执行 setup-strata.ps1。

    $patch = (Resolve-Path ./im-salvo-backend/script/im-prepare.patch).Path
    git clone https://github.com/nosnakeob/rust-llm-lab.git rust-llm-lab-im
    Set-Location rust-llm-lab-im
    git switch --detach 56eadc471e4e63b14e3fd5259c473253c8151b39
    git apply --check $patch
    git apply $patch
    ./scripts/setup-strata.ps1
    cargo build --example im_prepare
    $env:IM_PREPARE = (Resolve-Path ./target/debug/examples/im_prepare.exe).Path
    $env:IM_DEVICE = "cuda"
    $env:IM_MODEL = "qwen3_5.2b_q4"
    cargo run -- fetch --model $env:IM_MODEL
    Set-Location ..

缓存同时需要 Qwen/Qwen3.5-2B 的 tokenizer_config.json。可在有网络的准备机用 Hugging Face CLI 执行 hf download Qwen/Qwen3.5-2B tokenizer_config.json。若模型使用独立模板还需 chat_template.jinja。离线部署时保留 HF 缓存的 refs、snapshots 和 blobs 结构。CPU 可设置 IM_DEVICE 为 cpu、IM_MODEL 为 qwen3_5.0_8b_q4，换用对应 0.8B 的权重和 Qwen/Qwen3.5-0.8B 分词器。不会因显卡失败自动改用其他设备。

用以下命令离线检查适配器。输出应包含模型路径和渲染好的测试提示，不要把真实对话用于诊断日志。

    $env:HF_HUB_OFFLINE = "1"
    '[{"assistant":false,"text":"你好"}]' | & $env:IM_PREPARE

在同一个终端配置数据库及服务。先按 im-salvo-backend/TIDB.md 准备 TiDB 专用空库并建表或迁移。已使用上版结构的库不必重复初始化。APP_DB_URL 由本机环境注入，APP_JWT_SECRET 使用独立随机值，以下示例仅用于本地开发。

    Set-Location im-salvo-backend
    $env:APP_DB_URL = $env:IM_TEST_DSN
    $env:APP_STORAGE = "tidb"
    $env:APP_JWT_SECRET = [Guid]::NewGuid().ToString("N")
    cargo run --locked --no-default-features

另开终端进入 im-svelte-frontend，按其 README.md 构建、设置 ORIGIN 并运行 npm start。默认 Rust 监听 127.0.0.1:8008，浏览器访问 http://127.0.0.1:3000/ 。有反向代理时为 /api/ask 和 /api/stream 禁用缓冲，允许长连接。若需要完全离线构建，必须预先缓存所有依赖和工具链。llm 仓库按自身约定不提交 Cargo.lock。

## 会话与数据

- 在简信页面输入 @AI 加空格和问题，或进入私人助手。前端把两种提问分别转换为 POST /assistant 的 public=true 或 false。原始 POST /chat 继续处理普通文字。
- 公共提问只给模型当前问题。提问者看到生成中的内容，最终回答落库后广播。其他用户收到问题和最终回答。私人请求只读写当前登录用户的会话，绝不进入公共发布频道。
- 私人会话复用 conversation 表的 ai_chat 类型，保留用户 UUID 作为会话主键并校验所有者。每人一个会话，页面显示最新 50 条。推理取最近 12 条中的完整问答，含当前问题最多 2000 个字符，当前问题不超过 1000 字。此限制按字符估算，复杂输入仍可能达到模型上下文上限。
- 私人历史存于服务端数据库，管理员具备相应数据库权限时可以读取。没有端到端加密。会话缓存、数据库、模型及推理程序应在可信环境自行维护。
- SSE 事件包括 question、delta、done、error。AI 回复以空 sender_id 和 content.assistant 标记，并记录 reply_to。数据仍可使用六表迁移工具导出，迁移文件包含个人对话，应妥善保管。
- 需要停用时取消 IM_PREPARE 并重启后端。需要回退代码时，恢复上一版前后端提交及对应配置。此版没有变更表结构，回退前应保留数据快照。

## 测试

后端与浏览器用例仅针对一次性隔离测试库。后端脚本使用仓库内公开的 alice 测试账号。使用前先执行 cargo build --locked --no-default-features，然后在同一环境中运行 python script/assistant_smoke.py。前端启动后设置 CHAT_TEST_ORIGIN 为本机地址，执行 python tests/assistant.py。该测试会新建两个用户并请实际模型回忆代号，换模型后语义断言可能变化。执行 node tests/stream.mjs 可独立验证中文 SSE 拆包。
