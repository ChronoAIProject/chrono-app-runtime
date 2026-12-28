# 运行两套独立的 Summer 应用

[返回选型指南](README.zh-CN.md)。在库仓根目录用 Rust 1.97.0 启动。两个程序分别占用一个终端，只监听本机回环地址。它们不自发请求，按 Ctrl+C 后才开始正常停机。省略端口变量时，使用程序打印的随机端口。首次构建需能取得锁定的公开依赖。示例使用内联配置，Summer 可能提示找不到 `./config/app.toml`。

## 看板在首次访问前更新

```sh
export BOARD_FILE="$(mktemp)"
printf '7\n' > "$BOARD_FILE"
printf 'Source file %s\n' "$BOARD_FILE"
BOARD_PORT=38101 cargo +1.97.0 run --locked --features periodic,summer --example summer_board
```

看到 GET 地址时，[看板](examples/summer_board.rs)已经发布第一版。在第二个终端把 `BOARD_FILE` 设为刚才打印的绝对路径，先更新源。等下一个 250 毫秒的窗口发布后再第一次读取。

```sh
printf '9\n' > "$BOARD_FILE.next"
mv "$BOARD_FILE.next" "$BOARD_FILE"
curl -i http://127.0.0.1:38101/board
```

预期 200 和正文 `9`。文件中放单调不减的无符号版本号。加载失败不会延长已有值的有效期，超过 1 秒返回 503。首次加载失败直接退出。每个副本独立更新，允许跳版。若只准一个副本发布共享结果，另用独占作业。停机后可删除自己创建的临时源文件。

## 受理发货，再查询打印回执

准备独立的 MongoDB 和 Redis 7.2+，设置 `MONGODB_URI` 和 `REDIS_URL`。Redis 需要 Streams、AOF、`noeviction`、`CONFIG GET` 和 `WAITAOF`。本地演练使用 `appendfsync always`。示例不能加载 `REDIS_CA_FILE`，不得关闭证书验证。

```sh
export MONGODB_DATABASE="shipping_$(uuidgen | tr -d '-')"
export LABEL_TENANT=warehouse
printf 'Database %s\n' "$MONGODB_DATABASE"
LABEL_PORT=38102 cargo +1.97.0 run --locked --features commands,workflow,summer --example summer_jobs
```

在另一个终端运行。租户名允许 1–64 个 ASCII 字母、数字或连字符。本地示例没有认证，接入真实服务时从授权上下文取得租户。

```sh
curl -i -X POST http://127.0.0.1:38102/labels/42
curl -i http://127.0.0.1:38102/labels/42
```

[发货程序](examples/summer_jobs.rs)只允许正整数货件号，0 返回 400。202 包含 `shipment` 和 `message_id`，只确认 Redis 本机刷盘。503 的 `Rejected` 表示本次没有入队，`Unknown` 表示结果不明，须按原键查证。仅登记意图不会打印。断开 HTTP 后，真正投递的工作仍可推进。

- GET 的 `Ready` 只说明已登记。`Unknown` 需要按租户、货件、步骤和输入查询。最终成功看 `Completed` 和独立打印日志的原 `receipt`。再次提交同键可得到不同消息 ID，打印凭据保持一致。
- 模拟打印机使用独立的 `printer` 集合。确认拒绝且没有重试预算时进入 `Exhausted`。只有已持久化的完成或最终拒绝才能确认消息。失联且无法查证时保留未决。
- 流名为 `<数据库>:<租户>:labels`。保持 `label-workers` 消费组，每实例同时处理 1 条，接管等待 5 秒。步骤超时 1 秒，自动重发预算 0。部署前按最长处理时长、暂停、网络尾延迟和供应商查证能力重新选值。

## 关停、恢复和清理

[共享宿主](examples/support/host.rs) 等待 Ctrl+C 或后台故障，停收 HTTP、停领任务，再等待在途请求和工作。HTTP 最多排空 3 秒。工作任务的启动与退出期限看板各 3 秒、发货各 10 秒。正常退出码 0。初次加载失败、存储不满足条件、工作故障或超时会报告错误并非零退出。看板保留原文件，发货保留原库、流和消费组。

重新启动时沿用原数据库、租户、流和组名。按原键查未决结果。只有确认上次请求已终止且没有生效，或在供应商保证的去重窗口内，才考虑重试。示例打印机每次调用都会产生新凭据，没有这样的去重保证。停机后确认没有未决工作，才能清理自己创建的专用测试库和流。需要交接旧消息时保留原件。

## 用例与故障注入

[看板驱动](tests/board/acceptance.rs) 控制输入，在无人订阅时加载版本 9，再通过 HTTP 确认。另两项验证初始加载失败和工作故障后的请求排空。命令应执行 3 项。手动文件读写用上面的看板程序。

```sh
cargo +1.97.0 test --locked --features periodic,summer --example summer_board -- --nocapture
```

[发货驱动](tests/shipping/recovery.rs) 使用专用的 `TEST_MONGODB_URI`、`TEST_REDIS_URL`，另外要有 MongoDB `collMod`、Redis `RENAMENX` 和临时库与流清理权限。完整故障验收同时配置两个独立 Redis。将 `TEST_REDIS_NO_AOF_URL` 指向关闭 AOF 的实例，将 `TEST_REDIS_DENIED_URL` 指向启用 AOF、`noeviction`、`maxmemory 1` 字节的实例。缺哪一项就没有该项故障证据。请勿在业务实例上修改配置。

```sh
cargo +1.97.0 test --release --locked --features commands,workflow,summer --example summer_jobs -- --ignored --exact application_job_recovery --show-output
```

只应运行 1 项，退出码 0。它会验证无效输入、登记失败、错误键类型和两类持久化故障。调用打印机后让进度保存失败，查到 `Unknown` 和 `interrupted pending=1`。接管后重投 42、断开 43，二者各打印一次。44 的明确拒绝用尽预算。再中断消息确认，恢复 32 笔积压，期望 `backlog=32 effects=32 pending=0`。测试会尝试清除隔离数据。意外中断后保留日志，核对本次生成的随机库名和流名再清理。
