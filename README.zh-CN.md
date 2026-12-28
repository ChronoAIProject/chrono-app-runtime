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

## 单独运行一种选择

在干净的库检出根目录使用 Rust 1.97.0，按需选一条命令。Cargo 特性决定编译哪些模块，服务一栏列出运行时实际需要的存储。无需启动应用或 Web 服务。

| 示例 | 服务 | 成功输出 | 失败后怎么办 |
|---|---|---|---|
| [按需刷新](examples/refresh.rs) | 无 | `fresh value = 42` | 先修正缺失、冲突、未知或年龄上限为零的参数。示例中正常时效为 30 秒，选 `max-age-ms=35000` 允许失败后使用总年龄不超过 35 秒的旧值。 |
| [定时快照](examples/periodic.rs) | 无 | `background=9 requests=0 first_read=9`，随后 `actor stopped` | 检查年龄和 `stale` 标记，等待下一次成功加载，或停止执行者。 |
| [同步提交](examples/durable_command.rs) | MongoDB | `saved revision=1 retry=1` | 按原业务键和输入对账。缺少前序事件就等待。 |
| [异步入队](examples/queued_command.rs) | Redis | `accepted id=<ID> committed=unknown` | 先核对原业务键。若无法验证刷盘，保留同步路径。 |
| [独占发布](examples/exclusive_job.rs) | MongoDB | `previous_owner=rejected published_seats=2` | 失去租约就停写，回执丢失就读原任务文档。 |
| [可恢复工作流](examples/recoverable_workflow.rs) | MongoDB | `unknown -> completed sends=1 receipts=1` | 按操作和步骤向服务商查证。没有证据时保留未知。 |

只用可销毁的实例。MongoDB 示例设置 `TEST_MONGODB_URI`，需允许创建索引、删除独立测试数据库。Redis 示例设置 `TEST_REDIS_URL`，使用支持 Streams、`CONFIG GET` 和 `WAITAOF` 的 Redis 7.2 或更高版本，开启 AOF 并配置 `noeviction`。示例拒绝跳过 TLS 校验的连接和 `TEST_REDIS_CA_FILE`。成功后程序清理自己的测试数据，以状态码 0 退出。若中途终止，先留存输出，检查后再销毁专用实例。

```sh
cargo run --locked --example refresh -- reject-expired
cargo run --locked --features periodic --example periodic
cargo run --locked --features commands --example durable_command
cargo run --locked --features commands --example queued_command
cargo run --locked --features commands --example exclusive_job
cargo run --locked --features workflow --example recoverable_workflow
```

两条命令使用[同一笔预约](examples/support/booking.rs)。租户 1 在版本 0 用请求 1 预订资源 4 的两个座位。同步写入等日志确认，重试仍找回版本 1。入队示例没有启动消费者，ID 只能证明 Redis 本机刷盘，查询视图还可能落后。演示结束就删除这条合成流。真实业务中应保留请求，直到所有必要消费者都能恢复。

Rust 在调用处检查策略类型，区分 `Accepted` 和 `Committed`。即使枚举只有一种选择，调用者也要明确写出取舍。启动时验证访问权限、持久化和时间预算。业务方负责授权、键的作用域、历史保留和外部幂等。MongoDB 的单文档条件发布无法阻止外部接口被调用两次。

**排除相邻但不合适的方案。** 只要最新值就比较按需和定时刷新，是否需要在没人访问时更新决定选哪一个。逐笔保留时用持久日志，明确答复时要提交还是只要受理。多个副本能各自刷新，只有共享写入需要争夺发布资格。外部调用失联还须按原键查证，租约过期不能证明操作没有生效。无法查证又不支持去重时，保留未知。授权、键的作用域、新鲜度、允许的丢失和失联处理未确定前，先补齐这些条件。

## 组合使用与恢复

| 使用者要看到什么 | 程序、输入与验收 |
|---|---|
| 首次 HTTP 请求就能看到无人访问期间的更新 | [Summer 看板](examples/summer_board.rs)读取文件，[启动和停止](summer.zh.md#看板在首次访问前更新)，[三项行为验收](tests/board/acceptance.rs)。 |
| 受理后可查回唯一打印凭据 | [Summer 发货](examples/summer_jobs.rs)需要 MongoDB 和 Redis，[提交、查证和清理](summer.zh.md#受理发货再查询打印回执)，[故障和接管验证](tests/shipping/recovery.rs)。 |
| 同一笔预订从受理到提交，再到可读 | [两席对照](booking.zh.md)使用 MongoDB 和 Redis。[测量](tests/booking.rs)在预热后每条路径各执行 3 轮，每轮 128 笔。 |
| 交接后仅发布最新检查 | [版本与并发](latest.zh.md)演示取消归还许可。MongoDB [条件写与重启](tests/latest.rs)单独验证持久待办。 |
| 两份本地榜单只有一份能正式发布 | [窗口与租约](window.zh.md)区分来源期限和租约期限。[接管与重连](tests/window.rs)使用 MongoDB。 |

两个应用共用[停止逻辑](examples/support/host.rs)，分别启动。演练由独立 Rust 测试驱动。限额、输入绑定、投影补建与外部效果查证由示例应用组合。库的[五项严格证明](.chrono-harness/projects.json)覆盖策略判断。MongoDB 的实际筛选、Redis 的刷盘与重投、HTTP 关停仍需在隔离环境中验证。三组测量使用优化构建，仅反映本次输入与环境。确认实际通过数和退出码，忽略或筛选为空的测试没有提供这些结果。

## 运行一次刷新

使用 Rust 1.97 或更高版本。在所选发布版本的干净检出根目录执行以下命令，在仓库外新建应用并固定当前源码提交。默认构建只依赖 Tokio，无需其他服务。已有应用沿用自己验证过的版本，在原依赖上启用所需功能。

```sh
revision=$(git rev-parse HEAD)
cargo new --bin ../refresh-demo
cd ../refresh-demo
cargo add chrono-app-runtime --git https://github.com/ChronoAIProject/chrono-app-runtime --rev "$revision"
cargo add tokio@1 --features macros,rt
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

**读取前和返回前都要核对授权。** 读取固定版本文件时，按授权域、用户、资源和版本分开缓存。等待、命中缓存或在冷却期回退后，再次确认权限和原访问期限。命中不能续期。[回退实现](src/refresh.rs)核对上次成功加载距今的时间。当前用户能否收到这份数据，仍由调用方判断。

## 按需启用其他特性

例如，在 `Cargo.toml` 的 `chrono-app-runtime` 依赖花括号内增加 `features = ["periodic"]`，从 `chrono_app_runtime` 下对应模块引入类型。以下调用列出每种选择需要提供的实参。

### 定时快照

调用 `PeriodicSnapshot::start(period, PeriodicTradeoff::SkipIntermediateWithin(max_age), Audience::Always, clock, load)?`。周期必须是正整数毫秒，年龄上限必须大于零。提供 UTC 毫秒时钟和能安全取消的加载函数，在函数内设置 I/O 超时。成功返回 `Some((revision, complete_view))`，失败返回 `None`。选择 `Audience::WhileSubscribed` 时，为每位观察者保留一个 `board.subscribe()` 接收端。

在 `WhileSubscribed` 模式下，最后一位观察者释放接收端后，不再启动新的空闲加载。重新订阅后等下个窗口或变更通知。按来源能保证的范围选择通知。

- 版本号覆盖整份视图时，调用 `board.invalidate(Change::Revision(revision)).await`。只需追到已请求的最高版本。正在加载的结果如果已经覆盖该版本，就[省去下一次扫描](tests/periodic.rs#L143-L156)。
- 每个变更对象都要核对时，调用 `board.invalidate(Change::Key(key)).await`。加载期间相同键会合并。待查的 64 个不同键仍可用 `Scope::Keys` 传递，[第 65 个不同键](tests/periodic.rs#L159-L185)会触发 `Scope::All`。局部加载失败后，下次有机会时须全量读取。即使只收到一个键，也要返回可完整替换的视图。

`invalidate` 成功只确认已记下变更。等到 `Completion::Published(revision)` 并核对版本，才能确认所需视图已在本机发布。调用 `board.read().await` 时，检查 `stale` 标记或 `Cold`、`Expired`、`Stopped` 错误。成功重读同一版本也会重置本地发布年龄。要限制[来源数据的年龄](tests/window.rs)，请保留采集时间，在读取和展示时分别核对。

### 命令与独占发布

`commands` 特性使用 [chrono-kameo-es v0.7.0](https://github.com/ChronoAIProject/chrono-kameo-es/tree/9102cd16f0f6a793662aabfd758453daec76dc47)。两条命令路径都要按租户和聚合划分流。重试时保留原始 `Request { key, expected_revision, input }`。版本零代表空日志。

- **同步提交。** 每个聚合用 `DurableCommand::WaitForCommitOrReportUnknown.open(journal)` 打开一个写入端，调用 `writer.commit(&request, observe).await`。纯函数 `observe` 返回 `History`，给出当前版本。如果见过这个键，还要提供原始版本并说明输入是否相同。重试窗口内要保留这些历史。相同请求可找回 `Committed { key, revision }`，修改输入会冲突。缺少前序事件就等待，结果未知就按日志核对。
- **异步入队。** 传入 `RedisStream`，调用 `QueuedCommand::AcceptRedeliveryAndDelayedVisibility.enqueue(&stream, &request).await`。分别保存受理回执 `Accepted { key, message_id }` 和提交结果。若超时导致受理状态未知，用原业务键核对。调用方运行消费者，按原业务键提交，持久处理成功后才确认消息。查询视图的版本要另行核对。
- **独占发布。** 为任务准备专用 MongoDB 集合、带作用域的键和 `NonZeroU32` 毫秒租期，调用 `ExclusiveJob::PauseWritesOnLostOwnership { lease_ms }.acquire(db, collection, key).await?`。拿到 `Some(lease)` 才继续，允许续期时，在到期前调用 `lease.renew().await?`。若本次持有资格有硬性时限，就不要续租。只有 `lease.publish(result).await?` 返回 `true` 才能确认发布。MongoDB 同时核对持有者、代次、服务端到期时间和结果是否缺失。续租失败或匹配数为零就停写，回执丢失就查原记录。租约只保护当前文档，外部操作需要独立保护。

启用队列前，确认 Redis 版本至少为 7.2，支持 Streams，开启 AOF，使用 `noeviction`，有足够容量，并实测本机刷盘。[预订预检](examples/support/broker.rs)使用 `WAITAOF 1 0 1000`，[发货预检](examples/summer_jobs.rs)使用 `WAITAOF 1 0 3000`。最后一项参数是超时毫秒数。本机刷盘后，故障转移能否恢复仍取决于部署配置。v0.7.0 的流客户端只接收 URL。始终开启证书校验。若 TLS 需要单独注入私有根证书，或无法确认刷盘，保留原处理路径。

[预订消费者](tests/storage/commands.rs)先提交日志、发布通知，再确认命令。投影更新成功后才确认通知。按最低版本查询时，分别处理 `Missing`、`Behind`、`Ready` 和存储错误。漏掉通知后调用 `Journal::project_at_least`，从权威历史补建。撤回也写成更高版本。

按应用、环境、租户、协议版本和用途分流。消费组名保持稳定，每个实例使用独立名称。示例每次处理一项，接管等待 30 秒。上线前实测最长处理时间、暂停和网络尾延迟。在[故障演练](tests/storage/faults.rs)中，三次投递失败后保留原 ID 和待确认记录。补齐前置或修复输入，按业务键查证，并关联重投前后的 ID。核对所有必要组的未读和待确认记录后，[只裁剪可安全回收的前缀](https://github.com/ChronoAIProject/chrono-kameo-es/blob/9102cd16f0f6a793662aabfd758453daec76dc47/docs/stream-retention.md)。为积压、最长停机和 AOF 留足容量，空间不足时拒绝新受理。

### 可恢复工作流

调用 `RecoverableWorkflow::new(db, scope, WorkflowTradeoff::PauseUntilReconciled { timeout_ms, max_retries }).await?`，按应用、租户与服务商配额划分稳定的作用域、`NonZeroU32` 毫秒超时和整项操作共用的 `u16` 重试预算。用 `run.register(key, input_ref, steps).await?` 绑定不可变的输入与计划引用，步骤数类型为 `NonZeroU16`。

启动时和定时扫描时调用 `run.due().await?`，不依赖新消息唤醒。限制不同键之间的并发数。`run.defer_scope(deadline).await?` 只延长共享冷却期限，暂停后续准入。已发出的请求仍要查证。

1. 对到期的键调用 `run.drive(key, send, probe).await?`，每次最多发送一次。[工作流](src/workflow.rs)先把状态写成 `Unknown`，再发送请求。向服务商提供的幂等键包含作用域、业务键和从零开始的步骤序号（`progress.receipts.len()`）。尝试号只用于追踪。
2. 回执丢失时，用 `run.progress(key).await?` 查进度。即使没有剩余重试预算，仍可只读查证未知步骤。每一步都要取得对应的有效回执才能推进。`Effect::Applied` 中的引用不能全为空白，长度最多 128 字节。暂时查无记录时保留未知。
3. 若还有预算，只有确认原请求已结束且未生效，或服务商对同一操作、步骤和输入提供有效去重保证，才可重试。受到去重保护时，同次调用在查证后可以重发。扣除时钟偏差与传输余量后，[剩余去重时间](src/workflow_policy.rs)必须长于完整超时时间，刚好相等也不能重发。
4. 只有 `Phase::Completed` 代表整项完成。确认拒绝且没有预算时进入 `Exhausted`，保留已有回执。只对已确认且业务允许撤销的步骤执行补偿。参见[中断与恢复演练](tests/storage/workflow.rs)。

## 组合演练、故障与容量复验

`cargo test --locked` 验证默认构建。`cargo test --locked --all-features` 还会检查快照合并、策略与回执的类型约束和 Rustdoc 示例。涉及存储的文档片段只做编译验证，实际回执可用上面的独立程序核对。

原[命令组合演练](tests/storage/commands.rs)需要两种存储，输出 `handoff accepted=<ID> committed=1 rollback=1 pending=0`。原[工作流演练](tests/storage/workflow.rs)只需 MongoDB，要求允许在独立测试库中执行 `collMod`。预期输出 `key=batch phase=Completed attempts=3 receipts=2`，进度写入失败与任务取消后恢复均显示 `effects=1`。时间判断以 MongoDB 服务器为准。

```sh
cargo run --locked --features commands --example commands
cargo run --locked --features workflow --example workflow
```

使用专用实例运行这两个原有目标的 7 个真实存储用例，正常 Redis 设置 `appendfsync always`。[故障测试](tests/storage/faults.rs)还需两个实例。`TEST_REDIS_NO_AOF_URL` 关闭 AOF，`TEST_REDIS_DENIED_URL` 开启 AOF、使用 `noeviction` 并设置 `maxmemory 1`（1 字节）。这些设置会故意阻止确认。关闭 AOF 后流里仍可能有记录，内存不足拒写时没有记录，两者均不能确认受理。

```sh
cargo test --release --locked --all-features --example commands --example workflow -- --ignored --test-threads=1 --nocapture
```

需要单独复验时，在命令末尾加 `faults::` 运行故障场景，或加 `load::` 测量[队列与写入争用](tests/storage/load.rs)，或加 `reconciliation::` 测量[工作流恢复](tests/storage/reconciliation.rs)。保留优化构建，排除预热轮，在相同负载下比较微秒级耗时。[存储工作流](.github/workflows/examples.yml) 会验证受影响的 PR，并在发布前检查推送的确切提交。

设好四个存储地址后，运行 `sh .github/examples.sh` 可复验工作流的优化构建测试。它逐一核对[21 个通过的测试名和 4 条发货故障回执](tests/examples.expected)，覆盖命令、工作流、Summer 看板与发货、预订（含 `paired_latency`）、最新检查和榜单。Cargo 失败或缺少任一结果都会阻止发布。工作流还会分别运行原有 8 个程序。

## 在 Summer 中管理常驻任务

应用有常驻工作时才启用 `summer`。按业务另选 `periodic`、`commands` 或 `workflow`，仍须传入原操作的取舍。[原生插件](src/summer.rs) 从指定的应用按类型取组件，不创建监听器或数据库连接。Summer 0.7.2 组合暂时固定 TOML 合并依赖为 0.3.11，待[上游修复](https://github.com/summer-rs/summer-rs/pull/260)发布后复核。

1. 在 builder 上提供组件。同值类型的两份资源用不同的新类型区分。调用 `RuntimePlugin::new().task("reader", read).install(&mut builder)?` 后执行 `let app = builder.build().await?`。此时任务尚未启动。
2. 用 `let mut running = Running::start(&app, startup, grace).await?` 等待就绪。任务接收组件和 `Worker`，完成初始化后调用 `let stop = worker.ready()`。快照可在第一次发布后释放订阅，同时等待 `board.wait_for_shutdown()` 与 `stop.cancelled()`，收到取消就停止并等待 actor 退出。消息消费者可先核对持久性和消费组，再把 `stop.cancelled()` 传给 `RedisStream::consume`。已经可以受理时，专用阻塞连接仍可能尚未建立。
3. 同时等待 `running.failed()` 和宿主停止信号。任一触发就停止接收请求，保留原因，即使发生故障也要调用并等待 `running.shutdown()`。排空期限只计一次。超时会中断可取消的任务，未决效果仍需查证。不要分离任务或阻塞执行线程。丢弃句柄无法证明已排空。

用 `cargo test --locked --features summer --test summer` 运行[启动、取消和回收测试](tests/summer.rs)。需要重启就重新构建应用。

## 升级、停止和回退

1. 旧应用可以一直沿用现有依赖。开始接入时每次只改一个操作，保留原路径。升级前核对 Git 标签、`Cargo.lock` 中的实际提交、特性变化和数据兼容性。即使版本号相同，Cargo 也会区分不同包来源的类型。
2. 用隔离的旧数据样本演练重复请求、回执丢失、重启和旧版读取。先停止接收新任务，等原写入端处理完在途请求，再切换写入端。
3. 停机时先关闭入口和定时触发。按需刷新没有后台任务。定时快照调用 `board.shutdown().await`。未完成的独占任务先停写，再用 `lease.release().await` 释放租约。等在途任务结束、工作进程退出后再关闭连接。
4. 回退时先停止新写入。保留兼容消费者，直到写入组和投影组都没有未读、在途和待确认的任务。若由[单一所有者延迟写回](tests/storage/commands.rs#L385-L431)，`execute` 只确认入队。交接前须调用 `writer.flush().await?` 并等待旧写入端退出。保留结果未知的工作流记录。按业务键核清已受理的任务，并确认旧版能读回数据，再恢复原写入端。等所有运行中的代码不再依赖新版本，才恢复原依赖和锁文件。

## GitHub 版本发布

[发布工作流](.github/workflows/release.yml) 使用受检提交中的包版本。默认分支 `dev` 通过 `check / push` 和存储示例检查后发布测试版，例如 `v0.1.1-alpha.7`。后缀取自来源检查的运行编号，重跑时沿用原标签。`main` 通过同样的检查后发布正式版，例如 `v0.1.1`。在依赖里指定确切标签，用 `Cargo.lock` 核对实际提交。发布目标只有 [GitHub Releases](https://github.com/ChronoAIProject/chrono-app-runtime/releases)。

开始新一轮发布时，在 `dev` 上把 `[package].version` 调到更高的三段数字版本，同步更新 `Cargo.lock` 中的包版本。正式标签一旦存在，该版本就停止生成测试版。工作流会跳过已被更新提交取代的推送，核验原始检查及其执行次数，拒绝移动已有标签。发布中断时，重跑该次检查触发的 Release 工作流。已有标签若指向同一提交，可沿用它补发缺失的版本。在本地运行 `sh tests/release.sh` 可通过模拟 GitHub 调用验证发布逻辑。

## 参与开发

在可信的本仓检出中安装 mise，在根目录依次运行 `mise trust` 和 `mise run harness-setup`。主检出默认安装用户级定时维护服务，选项见[工具说明](.chrono-harness/USAGE.md)。在 [FILEMAP.json](.chrono-harness/FILEMAP.json) 登记变更输入和受影响的检查，并按 [Rust 与 Verus 说明](.chrono-harness/TEMPLATE.zh-CN.md#rust-verus) 开发。
