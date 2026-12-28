# chrono-app-runtime

[简体中文](README.zh-CN.md) · [Cargo features](Cargo.toml) · [Public modules](src/lib.rs)

Use this Rust library to refresh a local view, commit a command, queue work, publish under a lease or resume an interrupted operation. Importing it starts no workers. You supply the Tokio runtime, data sources, authorization and business rules.

## Choose the result you need

**What can the caller report when the call succeeds?** A message ID lets you report “accepted”. A committed revision lets you report “saved”. A query may still show an older revision. If a single conditional database update already gives you the required result, use that directly.

For each operation, identify the key and its scope, the required result, the cost you can accept and the action to take after a lost reply. Pass the matching enum at the call site. If no option fits, clarify the requirement before choosing.

| Required result | Entry point and Cargo feature | Cost and failure behavior |
|---|---|---|
| Read a value when requested | [`OnDemandRefresh`](src/refresh.rs) · default | One fetch at a time per instance. Callers may wait or receive an error during cooldown. |
| Refresh a local view on a clock | [`PeriodicSnapshot`](src/periodic.rs) · `periodic` | Each replica may load independently and skip intermediate revisions. A failed load leaves the last publication time unchanged. |
| Confirm a saved change | [`DurableCommand`](src/commands.rs) · `commands` | Wait for a journal commit. If the reply is lost, recover the revision using the original request. |
| Confirm receipt before processing | [`QueuedCommand`](src/commands.rs) · `commands` | Redis confirms a local disk flush. Expect redelivery and delayed visibility. |
| Publish one result across replicas | [`ExclusiveJob`](src/commands.rs) · `commands` | Only the current holder can publish in the lease document. On lost ownership, stop writing and allow time for takeover. |
| Resume ordered external effects | [`RecoverableWorkflow`](src/workflow.rs) · `workflow` | Keep progress in MongoDB. A lost reply may require a lookup or an indefinite pause. |

## Run just the choice you need

From a clean checkout with Rust 1.97.0, pick one command. The Cargo feature enables a module. The service column lists the only running stores that example uses. No web server or application setup is required.

| Example | Services | Expected output | If the call fails |
|---|---|---|---|
| [Refresh](examples/refresh.rs) | None | `fresh value = 42` | Fix a missing, conflicting, unknown or zero-age option before fetching. For a 30-second fresh window, `max-age-ms=35000` allows fallback up to a total age of 35 seconds. |
| [Periodic snapshot](examples/periodic.rs) | None | `background=9 requests=0 first_read=9`, then `actor stopped` | Check the age and `stale` flag. Wait for the next successful load or stop the actor. |
| [Durable command](examples/durable_command.rs) | MongoDB | `saved revision=1 retry=1` | Reconcile the original key and payload. Wait for a missing predecessor. |
| [Queued command](examples/queued_command.rs) | Redis | `accepted id=<ID> committed=unknown` | Check the original key before retrying. Keep the synchronous path if persistence cannot be verified. |
| [Exclusive job](examples/exclusive_job.rs) | MongoDB | `previous_owner=rejected published_seats=2` | Stop on lost ownership. After a lost reply, read the job document. |
| [Recoverable workflow](examples/recoverable_workflow.rs) | MongoDB | `unknown -> completed sends=1 receipts=1` | Probe the provider by operation and step. Leave an unconfirmed effect unknown. |

Use disposable services only. Set `TEST_MONGODB_URI` for MongoDB, permitting index creation and removal of the isolated database. Set `TEST_REDIS_URL` for Redis 7.2+ with Streams, AOF, `noeviction`, `CONFIG GET` and `WAITAOF`. The example rejects insecure TLS or `TEST_REDIS_CA_FILE`. Programs exit with status 0 after success and remove their own test data. If interrupted, preserve the output and inspect the disposable instance before discarding it.

```sh
cargo run --locked --example refresh -- reject-expired
cargo run --locked --features periodic --example periodic
cargo run --locked --features commands --example durable_command
cargo run --locked --features commands --example queued_command
cargo run --locked --features commands --example exclusive_job
cargo run --locked --features workflow --example recoverable_workflow
```

Compare the two commands using the same [reservation](examples/support/booking.rs). Tenant 1 requests two seats on resource 4 with request 1 at revision 0. The durable writer waits for the journal and recovers revision 1 on retry. The queue example has no consumer. Its ID proves local Redis persistence while a query can still be behind. It removes its synthetic stream after the demonstration. Keep real requests until every required consumer can recover.

Rust checks the strategy at each call and distinguishes `Accepted` from `Committed`. Even the single-variant choices require an explicit decision. At startup, verify access, persistence and time budgets. The caller owns authorization, key scope, history retention and external idempotency. A conditional MongoDB publication cannot prevent a second call to an external service.

Choose on-demand or periodic refresh only when you can skip intermediate values. An idle audience that still needs updates calls for periodic refresh. Use a journal when every change matters. Decide whether a receipt must prove commit or may prove admission alone. Multiple replicas can refresh independently. Only the shared publication needs a lease. For uncertain external effects, reconcile by key before retrying. If neither lookup nor deduplication is available, leave the outcome unknown. Establish authorization, key scope, freshness, loss tolerance and recovery before writing the call.

## Combine the choices

The two standalone [Summer applications](summer.zh.md) bind only to loopback. Start one in a terminal, then use the printed address in another. The [shared host](examples/support/host.rs) stops accepting requests on Ctrl+C or worker failure and allows three seconds for HTTP drainage. Success exits 0. A failed start, worker error or incomplete drain exits nonzero. The programs keep your data.

- **[Board](examples/summer_board.rs)** requires an existing file at `BOARD_FILE`. Put `7` in it, then run `cargo run --locked --features periodic,summer --example summer_board`. After startup replace the file with `9`. Allow a 250 ms refresh interval before the first GET to `/board`. Expect 200 and `9`. Invalid initial input fails startup. After a failed load, data older than one second returns 503. Stop before removing your file. Run the [three HTTP tests](tests/board/acceptance.rs) with `cargo test --locked --features periodic,summer --example summer_board`.
- **[Shipping](examples/summer_jobs.rs)** uses the isolated stores described above. Export `MONGODB_URI`, a fresh `MONGODB_DATABASE`, `REDIS_URL` and `LABEL_TENANT=warehouse`. The program rejects `REDIS_CA_FILE` and insecure URLs. Run `cargo run --locked --features commands,workflow,summer --example summer_jobs`. POST `/labels/42` returns 202 and a message ID after local persistence. GET the same resource for `Completed` and the printer receipt. A 503 distinguishes `Rejected` from `Unknown`. Reconcile unknown operations under the same tenant, input and step. Restart with the same database and tenant. Only remove the disposable database and `<database>:<tenant>:labels` stream after all work is resolved and consumers have stopped.

For [shipping recovery](tests/shipping/recovery.rs), supply all four `TEST_*` store URLs in the failure section, including both fault brokers. Grant `collMod` and `RENAMENX` in the isolated environment. The exact filter must run **one** test. Expect one pending entry after interruption, one label each for 42 and 43 after takeover, then 32 effects and zero pending entries after interrupted acknowledgements.

```sh
cargo test --release --locked --features commands,workflow,summer --example summer_jobs -- --ignored --exact application_job_recovery --show-output
cargo test --release --locked --features commands --test booking -- --ignored --test-threads=1 --nocapture
cargo test --release --locked --features commands --test latest -- --include-ignored --test-threads=1 --nocapture
cargo test --release --locked --features periodic,commands --test window -- --include-ignored --test-threads=1 --nocapture
```

| Rehearsal | Expected result and scope |
|---|---|
| [Booking](tests/booking.rs) · [method](booking.zh.md) | Two tests, both stores. Use two copies of a two-seat order to separate admission, commit and projection visibility. After warm-up each path runs three rounds of 128 orders. Rebuild missing views from the journal. |
| [Latest check](tests/latest.rs) · [handoff](latest.zh.md) | Four tests, MongoDB only. Leave `LATEST_HANDOFF` unset for an ordinary run. A late version 7 cannot overwrite 8. A cancelled task returns capacity. Independent pools can each admit two. To exercise process exit, run only `restart_before_dispatch` with `LATEST_HANDOFF=submit`, then repeat with its printed ticket. |
| [Standings](tests/window.rs) · [method](window.zh.md) | Two tests, MongoDB only. A cached read cannot extend source validity. Only the replacement owner publishes. Reconnect and recover all four windows, including warm-up. |

The drivers clean up their private data after the last stage succeeds. The submission process in the two-process handoff deliberately leaves its database for the next process. Preserve the original output after interruption and check ownership before cleanup. Check exit codes and actual counts. Skipped tests and empty filters provide no evidence. The [five strict proofs](.chrono-harness/projects.json) cover library policy decisions. The examples supply the application-specific limits and reconciliation. Repeat storage and HTTP checks at the deployment boundary. Release timings cover only the stated input, service configuration and measurement window.

## Run a refresh

Use Rust 1.97 or later. From a clean checkout of the release you selected, create a consumer outside the checkout. The command pins the exact source you are reading. The default build uses only Tokio and needs no services. In an existing application, keep your verified revision and enable features on that dependency.

```sh
revision=$(git rev-parse HEAD)
cargo new --bin ../refresh-demo
cd ../refresh-demo
cargo add chrono-app-runtime --git https://github.com/ChronoAIProject/chrono-app-runtime --rev "$revision"
cargo add tokio@1 --features macros,rt
```

Put the following in `src/main.rs`. Run `cargo run`. The program prints `fresh value = 42` and exits with status 0.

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

Share one cache per source and access scope. Here a hit stays fresh for less than 30 seconds. The initial miss triggers a fetch immediately. A retry must wait at least 5 seconds after the last completion. Pass a lazy fetch future. Waiters recheck the cache before fetching. Cancellation releases the slot and retains the attempt start time.

With `RejectExpired`, a failed fetch or cooldown returns an error. If older data is safe, use `RefreshTradeoff::ServeLastSuccessUpTo(limit)`. This inclusive limit applies to fallback only. Enforce any hard age limit in the freshness predicate too. See the [refresh tests](tests/refresh.rs).

**Check access twice.** For a versioned file, scope the cache by authorization domain, user, resource and version. Check permission and the original access deadline before reading and again before returning the value, including after a wait, a hit or a fallback during cooldown. A cached hit never extends access. The [fallback path](src/refresh.rs) checks the age of the last successful fetch. The caller still decides whether this user may receive it.

## Enable one more feature

Add, for example, `features = ["periodic"]` to the `chrono-app-runtime` entry in `Cargo.toml`. Use the corresponding module under `chrono_app_runtime`. The calls below show which arguments your code supplies.

### Periodic snapshots

Call `PeriodicSnapshot::start(period, PeriodicTradeoff::SkipIntermediateWithin(max_age), Audience::Always, clock, load)?`. Supply a positive whole-millisecond period, a positive age limit, a UTC millisecond clock and a cancellation-safe loader with an I/O timeout. Return `Some((revision, complete_view))` or `None` on failure. With `Audience::WhileSubscribed`, keep a `board.subscribe()` receiver for each viewer.

Dropping the last receiver in `WhileSubscribed` mode stops new idle loads. After resubscribing, allow for the next window or invalidation. Choose the notification according to what the source can prove.

- If a revision covers the entire view, call `board.invalidate(Change::Revision(revision)).await`. The actor keeps the highest requested revision. An in-flight load that already covers it can [avoid another scan](tests/periodic.rs#L143-L156).
- If every changed object needs inspection, call `board.invalidate(Change::Key(key)).await`. During a load, repeated keys coalesce. A pending set of 64 distinct keys still fits `Scope::Keys`. The [65th distinct key](tests/periodic.rs#L159-L185) switches it to `Scope::All`. A failed partial load requires a full scan at the next opportunity. Return a complete replacement view even for a single key.

Success from `invalidate` acknowledges scheduling. To verify publication, observe `Completion::Published(revision)` and check the required revision. On `board.read().await`, handle `stale`, `Cold`, `Expired` and `Stopped`. Reloading the same revision successfully resets local publication age. To limit [source age](tests/window.rs), preserve the acquisition time and check it again on reads and display.

### Commands and exclusive publication

The `commands` feature uses [chrono-kameo-es v0.7.0](https://github.com/ChronoAIProject/chrono-kameo-es/tree/9102cd16f0f6a793662aabfd758453daec76dc47). For both command paths, scope a stream by tenant and aggregate. Preserve `Request { key, expected_revision, input }` across retries. Revision zero means an empty journal.

- **Commit.** Open `DurableCommand::WaitForCommitOrReportUnknown.open(journal)` once per aggregate. Call `writer.commit(&request, observe).await`. The pure `observe` function returns `History` with the current head. For a known key it also supplies the original revision and whether the payload matches. Keep that history for the retry window. An identical request recovers `Committed { key, revision }`. Changed input conflicts. Wait for a missing predecessor and reconcile an unknown result against the journal.
- **Queue.** Call `QueuedCommand::AcceptRedeliveryAndDelayedVisibility.enqueue(&stream, &request).await` with a `RedisStream`. Track `Accepted { key, message_id }` separately from the commit. If a timeout leaves admission unknown, reconcile by the original key. The host runs the consumer, commits by the original key and acknowledges only after durable processing. Check the projected revision separately.
- **Publish.** Call `ExclusiveJob::PauseWritesOnLostOwnership { lease_ms }.acquire(db, collection, key).await?` with a dedicated MongoDB collection, scoped key and `NonZeroU32` lease duration. Proceed only with `Some(lease)`. Renew with `lease.renew().await?` before expiry only if allowed. A hard limit on ownership forbids extending it. Only `lease.publish(result).await?` returning `true` confirms publication. MongoDB checks the owner, generation, server-side expiry and absence of a result together. Stop on a failed renewal or zero matches. Read the record after a lost reply. The lease protects this document alone. An external side effect needs its own protection.

Before queueing, verify Redis Streams, AOF, `noeviction`, capacity and local persistence on Redis 7.2 or later. The [booking preflight](examples/support/broker.rs) uses `WAITAOF 1 0 1000` and the [shipping preflight](examples/summer_jobs.rs) uses `WAITAOF 1 0 3000`. The last argument is a timeout in milliseconds. Local persistence leaves failover recovery dependent on deployment settings. The v0.7.0 stream client accepts only a URL. Keep certificate checks enabled. Stay on the existing path if TLS requires injecting a private root or the flush guarantee is unavailable.

The [booking consumer](tests/storage/commands.rs) commits to the journal, publishes a notice, then acknowledges the command. Acknowledge the notice only after updating the projection. A minimum-revision query can return `Missing`, `Behind`, `Ready` or a storage error. Use `Journal::project_at_least` to rebuild from the authoritative history after missed notices. Record a withdrawal as a higher revision.

Separate streams by application, environment, tenant, protocol version and purpose. Keep consumer groups stable and instance names unique. The example processes one item at a time and allows 30 seconds before takeover. Measure the longest processing time, pauses and network delays before choosing a production interval. In the [failure rehearsal](tests/storage/faults.rs), after three failed deliveries retain the pending entry and original ID. Restore missing predecessors or repair the input and reconcile by business key. Link any replacement ID to the original. [Trim only a safe prefix](https://github.com/ChronoAIProject/chrono-kameo-es/blob/9102cd16f0f6a793662aabfd758453daec76dc47/docs/stream-retention.md) across all required groups. Allow space for pending and unread work, the longest outage and AOF overhead. Refuse new work before capacity runs out.

### Recoverable workflows

Call `RecoverableWorkflow::new(db, scope, WorkflowTradeoff::PauseUntilReconciled { timeout_ms, max_retries }).await?` with a stable application, tenant and provider quota scope, a `NonZeroU32` timeout and a `u16` retry budget for the whole operation. Bind an immutable input and plan reference using `run.register(key, input_ref, steps).await?` with `NonZeroU16` steps.

Scan `run.due().await?` on startup and on a schedule, independently of new messages. Bound concurrency across keys. `run.defer_scope(deadline).await?` extends the shared cooldown for future admissions. Reconcile calls already sent.

1. Call `run.drive(key, send, probe).await?` for a due key. Each call sends at most once. The [workflow](src/workflow.rs) records `Unknown` before dispatch. Use scope, key and zero-based step (`progress.receipts.len()`) for provider deduplication. Use attempt numbers for tracing.
2. After a lost reply, read `run.progress(key).await?`. Probe an unknown step read-only, even if no retries remain. Only a valid receipt for that step advances the plan. `Effect::Applied` requires a nonblank reference of at most 128 bytes. A missing lookup alone leaves the effect unknown.
3. With budget remaining, retry only after definitive evidence that the old request stopped without effect, or under a provider guarantee for the same operation, step and input. A protected replay can follow a probe in the same call. After subtracting safety margins, the [remaining deduplication window](src/workflow_policy.rs) must exceed the full timeout. An exact tie fails.
4. Only `Phase::Completed` confirms all steps. A definitive refusal without budget leads to `Exhausted`. Keep existing receipts. Compensate only confirmed steps that the business permits you to reverse. See [interruption and recovery](tests/storage/workflow.rs).

## Rehearse handoff, failure and recovery

`cargo test --locked` checks the default build. `cargo test --locked --all-features` adds snapshot coalescing, strategy and receipt type checks, and Rustdoc examples. Storage snippets compile without connecting. Use the runnable examples above for real receipts.

The original [commands rehearsal](tests/storage/commands.rs) needs both stores and prints `handoff accepted=<ID> committed=1 rollback=1 pending=0`. The [workflow rehearsal](tests/storage/workflow.rs) needs only MongoDB and permission for `collMod` in its own database. Expect `key=batch phase=Completed attempts=3 receipts=2`, then `effects=1` after each recovery. Deadlines use MongoDB server time.

```sh
cargo run --locked --features commands --example commands
cargo run --locked --features workflow --example workflow
```

Run the seven live tests for these two original targets on isolated instances with Redis `appendfsync always`. For the [failure tests](tests/storage/faults.rs), add `TEST_REDIS_NO_AOF_URL` with AOF disabled and `TEST_REDIS_DENIED_URL` with AOF on, `noeviction` and `maxmemory 1` byte. These settings deliberately prevent confirmation. Disabling AOF can still leave a stream entry. A refused write leaves none. Neither outcome permits an acceptance receipt.

```sh
cargo test --release --locked --all-features --example commands --example workflow -- --ignored --test-threads=1 --nocapture
```

To isolate a scenario, append `faults::` for faults, `load::` for [queue and contention measurements](tests/storage/load.rs), or `reconciliation::` for [workflow measurements](tests/storage/reconciliation.rs). Keep release mode, exclude the warm-up round and compare microseconds under the same load. The [storage workflow](.github/workflows/examples.yml) checks affected pull requests and the exact push commit before publication.

With all four store URLs set, run `sh .github/examples.sh` to repeat the workflow's release-mode tests. It checks the [21 passing test names and four shipping fault receipts](tests/examples.expected) across commands, workflow, the Summer board and shipping apps, booking (including `paired_latency`), latest checks and standings. A failed Cargo command or a missing result blocks publication. The workflow also runs the eight original programs separately.

## Run supervised work with Summer

Enable `summer` only if a Summer application has resident workers. Add `periodic`, `commands` or `workflow` for the actual operation. Each retains its required choice. The [native plugin](src/summer.rs) resolves typed components on the supplied app. It opens no sockets or databases. With Summer 0.7.2 the feature pins the TOML merge dependency to 0.3.11 until [the upstream fix](https://github.com/summer-rs/summer-rs/pull/260) ships.

1. Supply typed resources on the builder. Wrap distinct resources of the same type in separate newtypes. Call `RuntimePlugin::new().task("reader", read).install(&mut builder)?`, then `let app = builder.build().await?`. Nothing has started.
2. Call `let mut running = Running::start(&app, startup, grace).await?`. A worker takes its component and a `Worker`. After real initialization, use `let stop = worker.ready()`. A snapshot can wait for its first publication, release the subscription and select between `board.wait_for_shutdown()` and `stop.cancelled()`. Stop and join the board on cancellation. A stream consumer can check persistence and group availability and pass `stop.cancelled()` to `RedisStream::consume`. Admission readiness does not prove the dedicated blocking reader has connected.
3. Monitor `running.failed()` alongside the host signal. Stop accepting traffic on either, preserve the cause and await `running.shutdown()` even after failure. The grace period starts once. A timeout aborts cooperative tasks and leaves uncertain effects for reconciliation. Avoid detached tasks and blocking callbacks. Dropping the handle gives no drain receipt.

Run `cargo test --locked --features summer --test summer` for [startup, cancellation and rollback](tests/summer.rs). Rebuild the app to restart a consumed plan.

## Upgrade, stop and roll back

1. Existing applications can retain their current dependencies until they opt in. Adopt one operation at a time. Keep the original path available. Review the Git tag, resolved commit in `Cargo.lock`, feature changes and data compatibility before each upgrade. Cargo treats types from different package sources as distinct even at the same version.
2. Test the new path with an isolated copy of existing data. Check duplicates, a lost reply, restart and the old reader. Switch writers only after stopping admission and draining the previous writer.
3. To shut down, stop new work and timers. Refresh has no worker. Await `board.shutdown().await` for snapshots. Stop writes before releasing an unfinished lease with `lease.release().await`. Drain in-flight work and join workers before closing connections.
4. To roll back, stop new writes. Keep compatible consumers until both writer and projection groups have drained unread, in-flight and pending work. For a [single write-behind owner](tests/storage/commands.rs#L385-L431), `execute` confirms queue admission. Call `writer.flush().await?` and join the old owner before handoff. Preserve unresolved workflow records. Restore the previous writer only once you can account for accepted work by key and read the persisted data. Restore the previous dependency and lockfile when no active code needs the newer version.

## GitHub releases

The [release workflow](.github/workflows/release.yml) uses the package version in the checked commit. After `check / push` and the storage examples succeed, the default branch `dev` publishes a prerelease such as `v0.1.1-alpha.7`. The suffix is the source check's run number, so a retry keeps the same tag. The same checks on `main` allow publication of the stable tag, for example `v0.1.1`. Use the exact tag in your dependency and check the resolved commit in `Cargo.lock`. Publication goes to [GitHub Releases](https://github.com/ChronoAIProject/chrono-app-runtime/releases) only.

To start a new cycle, set a higher numeric `[package].version` on `dev` and update the corresponding `Cargo.lock` entry with it. Once the stable tag exists, previews for that version stop. The publisher skips superseded pushes, checks the original run and attempt, and refuses to move a tag. After an interrupted publication, rerun the Release workflow for that same check. A matching tag can be reused to finish a missing release. Run `sh tests/release.sh` locally to exercise the publisher with simulated GitHub calls.

## Contribute

For a trusted checkout of this repository, install mise and run `mise trust` and `mise run harness-setup` at the root. On a primary checkout setup installs a user maintenance timer by default. See the [tool guide](.chrono-harness/USAGE.md) for setup options. Register changed inputs and affected checks in [FILEMAP.json](.chrono-harness/FILEMAP.json). Follow the [Rust and Verus instructions](.chrono-harness/TEMPLATE.md#rust-verus).
