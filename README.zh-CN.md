# chrono-app-runtime

[English](README.md) · [Cargo 特性](Cargo.toml) · [公开模块](src/lib.rs)

这个 Rust 库支持按需刷新、定时快照、同步提交、异步入队、独占发布和工作流恢复。引入库不会启动后台任务。调用方负责提供 Tokio 运行时、数据源、授权和业务规则。

## 先选调用成功时能确认的结果

**现在能向用户承诺什么？** 拿到消息 ID 可以显示“已受理”，拿到提交版本才可以显示“已保存”。此时查询端仍可能读到旧版本。如果数据库的一次条件更新已能满足要求，直接使用即可。

设计每个操作时写清业务键和作用域、必须保证的结果、能接受的代价，以及丢失回执时如何处理。在调用处传入对应枚举。如果可选方案的代价都不能接受，先澄清需求。

| 需要的结果 | 入口与 Cargo 特性 | 代价与故障处理 |
|---|---|---|
| 有请求时才读取 | [`OnDemandRefresh`](src/refresh.rs) · 默认 | 同一实例每次只允许一个请求加载。其他请求可能等待，冷却期内可能返回错误。 |
| 定时更新本地视图 | [`PeriodicSnapshot`](src/periodic.rs) · `periodic` | 每个副本可独立加载，允许跳过中间版本。加载失败时保留上次成功发布的时间。 |
| 确认修改已保存 | [`DurableCommand`](src/commands.rs) · `commands` | 等待事件日志提交。回执丢失时用原请求找回提交版本。 |
| 先确认受理，稍后处理 | [`QueuedCommand`](src/commands.rs) · `commands` | Redis 确认本机刷盘。调用方接受重复投递和延迟可见。 |
| 多个副本只发布一份结果 | [`ExclusiveJob`](src/commands.rs) · `commands` | 只有当前持有者能在租约文档中发布。失去租约立即停写，接管可能需要等待。 |
| 中断后继续按顺序执行外部操作 | [`RecoverableWorkflow`](src/workflow.rs) · `workflow` | MongoDB 保存进度。回执丢失时要查证结果，证据不足可能一直暂停。 |

## 运行一次刷新

使用 Rust 1.97 或更高版本。在新的二进制项目中，将以下依赖写入 `Cargo.toml`。库默认只依赖 Tokio，运行本例无需启动其他服务。

```toml
[dependencies]
chrono-app-runtime = { git = "https://github.com/ChronoAIProject/chrono-app-runtime.git", tag = "v0.1.0" }
tokio = { version = "1", features = ["macros", "rt"] }
```

将这段代码写入 `src/main.rs`，运行 `cargo run`。程序打印 `fresh value = 42`，以状态码 0 退出。

```rust
use chrono_app_runtime::refresh::{OnDemandRefresh, RefreshTradeoff};
use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), &'static str> {
    let cache = OnDemandRefresh::new(RefreshTradeoff::RejectExpired);
    let value = cache.get_or_refresh(
        |_, age| age < Duration::from_secs(30),
        |last| last.is_none_or(|age| age >= Duration::from_secs(5)),
        async { Ok(42_u64) },
        "retry later",
    ).await?;
    assert_eq!(*value, 42);
    println!("fresh value = {value}");
    Ok(())
}
```

每个数据源和访问范围共享一个缓存。示例把未满 30 秒的值视为新鲜数据。首次未命中可以立即加载，后续重试须距上次加载结束至少 5 秒。传入尚未执行的加载任务，等待者取得锁后会再次检查缓存。取消加载会释放锁，保留本次尝试的开始时间。

使用 `RejectExpired` 时，加载失败或仍在冷却期会返回错误。只有在旧数据仍可安全使用时，才选择 `RefreshTradeoff::ServeLastSuccessUpTo(limit)`。回退时允许使用年龄恰好等于上限的旧值。普通命中由新鲜度条件决定，绝对时限也要写进该条件。参见[刷新测试](tests/refresh.rs)。

## 按需启用其他特性

例如，在上面的 `chrono-app-runtime` 依赖花括号内增加 `features = ["periodic"]`，从 `chrono_app_runtime` 下对应模块引入类型。以下调用列出每种选择需要提供的实参。

### 定时快照

调用 `PeriodicSnapshot::start(period, PeriodicTradeoff::SkipIntermediateWithin(max_age), Audience::Always, clock, load)?`。周期必须是正整数毫秒，年龄上限必须大于零。提供 UTC 毫秒时钟和能安全取消的加载函数，在函数内设置 I/O 超时。成功返回 `Some((revision, complete_view))`，失败返回 `None`。选择 `Audience::WhileSubscribed` 时，为每位观察者保留一个 `board.subscribe()` 接收端。

`board.invalidate(change).await` 确认已记下变更。等到 `Completion::Published(revision)` 才能确认本地发布。调用 `board.read().await`，检查 `stale` 标记或 `Cold`、`Expired`、`Stopped` 错误。即使只收到一个键的变更，加载也要返回可完整替换的视图。参见[定时快照测试](tests/periodic.rs)。

### 命令与独占发布

`commands` 特性使用 [chrono-kameo-es v0.7.0](https://github.com/ChronoAIProject/chrono-kameo-es/tree/9102cd16f0f6a793662aabfd758453daec76dc47)。两条命令路径都要按租户和聚合划分流。重试时保留原始 `Request { key, expected_revision, input }`。版本零代表空日志。

- **同步提交。** 每个聚合用 `DurableCommand::WaitForCommitOrReportUnknown.open(journal)` 打开一个写入端，调用 `writer.commit(&request, observe).await`。纯函数 `observe` 返回 `History`，给出当前版本。如果见过这个键，还要提供原始版本并说明输入是否相同。重试窗口内要保留这些历史。相同请求可找回 `Committed { key, revision }`，修改输入会冲突。缺少前序事件就等待，结果未知就按日志核对。
- **异步入队。** 传入 `RedisStream`，调用 `QueuedCommand::AcceptRedeliveryAndDelayedVisibility.enqueue(&stream, &request).await`。分别保存受理回执 `Accepted { key, message_id }` 和提交结果。若超时导致受理状态未知，用原业务键核对。调用方运行消费者，按原业务键提交，持久处理成功后才确认消息。查询视图的版本要另行核对。
- **独占发布。** 为任务准备专用 MongoDB 集合、带作用域的键和 `NonZeroU32` 毫秒租期，调用 `ExclusiveJob::PauseWritesOnLostOwnership { lease_ms }.acquire(db, collection, key).await?`。拿到 `Some(lease)` 才继续，到期前调用 `lease.renew().await?` 续租。只有 `lease.publish(result).await?` 返回 `true` 才能确认发布。续租失败或匹配数为零就停写，回执丢失就查原记录。租约只保护当前文档，外部操作需要独立保护。

启用队列前，确认 Redis 版本至少为 7.2，支持 Streams，开启 AOF，使用 `noeviction`，有足够容量，并实测 `WAITAOF 1 0 3000`。本机刷盘后，故障转移能否恢复仍取决于部署配置。v0.7.0 的流客户端只接收 URL。始终开启证书校验。若 TLS 需要单独注入私有根证书，或无法确认刷盘，保留原处理路径。

### 可恢复工作流

调用 `RecoverableWorkflow::new(db, scope, WorkflowTradeoff::PauseUntilReconciled { timeout_ms, max_retries }).await?`，使用稳定的租户与服务商作用域、`NonZeroU32` 毫秒超时和整项操作共用的 `u16` 重试预算。用 `run.register(key, input_ref, steps).await?` 绑定不可变的输入与计划引用，步骤数类型为 `NonZeroU16`。

启动时和定时扫描时调用 `run.due().await?`，限制并发数，对每个到期的键调用 `run.drive(key, send, probe).await?`。每次最多发起一次外部调用。向服务商提供的幂等键包含作用域、业务键和从零开始的步骤序号。遇到 `Unknown` 先做只读查询。重发前先核对剩余预算，再确认原操作已经停止且未生效，或服务商的去重保护足以覆盖整个重试过程。只有 `Phase::Completed` 代表全部完成。`Exhausted` 时保留已有回执。

## 运行四个示例

在本仓根目录使用 Rust 1.97.0。`cargo test --locked` 检查默认构建。`cargo test --locked --all-features` 还会检查快照合并、命令判断和不合法取舍的编译失败用例。两条命令都会跳过真实存储测试。

前两条示例命令不需要外部服务。后两条请使用**可销毁的本地实例**。两者都要设置 `TEST_MONGODB_URI`，命令示例还需要 `TEST_REDIS_URL`。MongoDB 需允许创建索引、执行 `collMod` 和删除测试数据库。专用 Redis 需支持 Streams、`CONFIG GET` 和 `WAITAOF`，开启 AOF，配置 `appendfsync always` 和 `noeviction`。命令示例会拒绝跳过 TLS 证书校验的连接和 `TEST_REDIS_CA_FILE`。

```sh
cargo run --locked --example refresh -- reject-expired
cargo run --locked --features periodic --example periodic
cargo run --locked --features commands --example commands
cargo run --locked --features workflow --example workflow
```

| 程序 | 预期结果 |
|---|---|
| [按需刷新](examples/refresh.rs) | 打印 `fresh value = 42`。换成 `max-age-ms=5000` 可允许限时回退。参数缺失、冲突、未知或年龄上限为零都会在加载前失败。 |
| [定时快照](examples/periodic.rs) | 最后一个订阅者离开后，时钟触发加载。程序输出 `background=9 requests=0 first_read=9` 和 `actor stopped`。 |
| [命令](examples/commands.rs) | 输出 `handoff accepted=<ID> committed=1 rollback=1 pending=0`。消息 ID 确认 Redis 本机刷盘，版本 1 由日志提交确认。示例也会验证租约过期的持有者无法发布。 |
| [工作流](examples/workflow.rs) | 输出 `key=batch phase=Completed attempts=3 receipts=2`。进度写入失败与任务取消后恢复均显示 `effects=1`。截止时间按 MongoDB 服务器时间判断。 |

复验[故障](examples/commands/faults.rs)和[负载](examples/commands/load.rs)还要两个隔离 Redis 地址。`TEST_REDIS_NO_AOF_URL` 指向关闭 AOF 的实例，`TEST_REDIS_DENIED_URL` 指向开启 AOF、使用 `noeviction` 且 `maxmemory 1`（1 字节）的实例。这些配置专门用于模拟确认失败，切勿用于共享实例。

```sh
cargo test --release --locked --all-features --example commands --example workflow -- --ignored --test-threads=1 --nocapture
```

使用优化构建才能覆盖故障和并发争用。应有 7 个用例通过，包括消息接管和工作流核对。用相同负载比较预热后的微秒级延迟。四个程序成功后自行退出，状态码为 0。存储用例成功后会删除临时键和数据库。若中断，先保留输出，核验后销毁专用实例。[存储工作流](.github/workflows/examples.yml) 会验证受影响的 PR，并在发布前用只读任务检查推送的确切提交。

## 升级、停止和回退

1. 旧应用可以一直沿用现有依赖。开始接入时每次只改一个操作，保留原路径。升级前核对 Git 标签、`Cargo.lock` 中的实际提交、特性变化和数据兼容性。即使版本号相同，Cargo 也会区分不同包来源的类型。
2. 用隔离的旧数据样本演练重复请求、回执丢失、重启和旧版读取。先停止接收新任务，等原写入端处理完在途请求，再切换写入端。
3. 停机时先关闭入口和定时触发。按需刷新没有后台任务。定时快照调用 `board.shutdown().await`。未完成的独占任务先停写，再用 `lease.release().await` 释放租约。等在途任务结束、工作进程退出后再关闭连接。
4. 回退时，为已入队和待确认的消息保留兼容消费者，保留结果未知的工作流记录。核清已受理的任务并确认旧版能读回数据，再恢复原写入端。等所有运行中的代码不再依赖新版本，才恢复原依赖和锁文件。

## GitHub 版本发布

[发布工作流](.github/workflows/release.yml) 使用受检提交中的包版本。默认分支 `dev` 通过 `check / push` 后发布测试版，例如 `v0.1.1-alpha.7`。后缀取自来源检查的运行编号，重跑时沿用原标签。`main` 的推送检查通过后发布正式版，例如 `v0.1.1`。在依赖里指定确切标签，用 `Cargo.lock` 核对实际提交。发布目标只有 [GitHub Releases](https://github.com/ChronoAIProject/chrono-app-runtime/releases)。

开始新一轮发布时，在 `dev` 上把 `[package].version` 调到更高的三段数字版本，同步更新 `Cargo.lock` 中的包版本。正式标签一旦存在，该版本就停止生成测试版。工作流会跳过已被更新提交取代的推送，核验原始检查及其执行次数，拒绝移动已有标签。发布中断时，重跑该次检查触发的 Release 工作流。已有标签若指向同一提交，可沿用它补发缺失的版本。在本地运行 `sh tests/release.sh` 可通过模拟 GitHub 调用验证发布逻辑。

## 参与开发

在可信的本仓检出中安装 mise，在根目录依次运行 `mise trust` 和 `mise run harness-setup`。主检出默认安装用户级定时维护服务，选项见[工具说明](.chrono-harness/USAGE.md)。在 [FILEMAP.json](.chrono-harness/FILEMAP.json) 登记变更输入和受影响的检查，并按 [Rust 与 Verus 说明](.chrono-harness/TEMPLATE.zh-CN.md#rust-verus) 开发。
