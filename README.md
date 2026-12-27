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

## Run a refresh

Use Rust 1.97 or later. In a new binary project, put these dependencies in `Cargo.toml`. The default library uses only Tokio. This example needs no running services.

```toml
[dependencies]
chrono-app-runtime = { git = "https://github.com/ChronoAIProject/chrono-app-runtime.git", tag = "v0.1.0" }
tokio = { version = "1", features = ["macros", "rt"] }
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

## Enable one more feature

Add, for example, `features = ["periodic"]` inside the `chrono-app-runtime` dependency above. Use the corresponding module under `chrono_app_runtime`. The calls below show which arguments your code supplies.

### Periodic snapshots

Call `PeriodicSnapshot::start(period, PeriodicTradeoff::SkipIntermediateWithin(max_age), Audience::Always, clock, load)?`. Supply a positive whole-millisecond period, a positive age limit, a UTC millisecond clock and a cancellation-safe loader with an I/O timeout. Return `Some((revision, complete_view))` or `None` on failure. With `Audience::WhileSubscribed`, keep a `board.subscribe()` receiver for each viewer.

`board.invalidate(change).await` acknowledges scheduling. Wait for `Completion::Published(revision)` to observe local publication. Check `board.read().await` for `stale`, `Cold`, `Expired` or `Stopped`. Even a key-specific invalidation needs a complete replacement view. See the [periodic tests](tests/periodic.rs).

### Commands and exclusive publication

The `commands` feature uses [chrono-kameo-es v0.7.0](https://github.com/ChronoAIProject/chrono-kameo-es/tree/9102cd16f0f6a793662aabfd758453daec76dc47). For both command paths, scope a stream by tenant and aggregate. Preserve `Request { key, expected_revision, input }` across retries. Revision zero means an empty journal.

- **Commit.** Open `DurableCommand::WaitForCommitOrReportUnknown.open(journal)` once per aggregate. Call `writer.commit(&request, observe).await`. The pure `observe` function returns `History` with the current head. For a known key it also supplies the original revision and whether the payload matches. Keep that history for the retry window. An identical request recovers `Committed { key, revision }`. Changed input conflicts. Wait for a missing predecessor and reconcile an unknown result against the journal.
- **Queue.** Call `QueuedCommand::AcceptRedeliveryAndDelayedVisibility.enqueue(&stream, &request).await` with a `RedisStream`. Track `Accepted { key, message_id }` separately from the commit. If a timeout leaves admission unknown, reconcile by the original key. The host runs the consumer, commits by the original key and acknowledges only after durable processing. Check the projected revision separately.
- **Publish.** Call `ExclusiveJob::PauseWritesOnLostOwnership { lease_ms }.acquire(db, collection, key).await?` with a dedicated MongoDB collection, scoped key and `NonZeroU32` lease duration. Proceed only with `Some(lease)`. Call `lease.renew().await?` before expiry. Only `lease.publish(result).await?` returning `true` confirms publication. Stop on a failed renewal or zero matches. Read the record after a lost reply. The lease protects this document alone. An external side effect needs its own protection.

Before queueing, verify Redis Streams, AOF, `noeviction`, capacity and `WAITAOF 1 0 3000` on Redis 7.2 or later. Local persistence leaves failover recovery dependent on deployment settings. The v0.7.0 stream client accepts only a URL. Keep certificate checks enabled. Stay on the existing path if TLS requires injecting a private root or the flush guarantee is unavailable.

### Recoverable workflows

Call `RecoverableWorkflow::new(db, scope, WorkflowTradeoff::PauseUntilReconciled { timeout_ms, max_retries }).await?` with a stable tenant and provider scope, a `NonZeroU32` timeout and a `u16` retry budget for the whole operation. Bind an immutable input and plan reference using `run.register(key, input_ref, steps).await?` with `NonZeroU16` steps.

Scan `run.due().await?` on startup and on a schedule. Call `run.drive(key, send, probe).await?` for each due key with bounded concurrency. Each call sends at most once. Use the scope, key and zero-based step as the provider's idempotency key. For `Unknown`, use a read-only probe. Check the retry budget first. Resend only if the earlier request stopped without effect or the provider guarantees deduplication throughout the retry. Only `Phase::Completed` confirms all steps. Preserve receipts on `Exhausted`.

## Run the four examples

Start at this repository's root with Rust 1.97.0. `cargo test --locked` checks the default build. `cargo test --locked --all-features` also checks snapshot coalescing, command decisions and compile-time rejection of invalid trade-offs. Both skip live storage tests.

The first two commands below run without services. For the others, use **disposable local instances**. Set `TEST_MONGODB_URI` for both and `TEST_REDIS_URL` for commands. MongoDB needs index creation, `collMod` and permission to drop the test databases. Use a dedicated Redis with Streams, `CONFIG GET`, AOF, `appendfsync always`, `noeviction` and `WAITAOF`. The commands example rejects insecure TLS and `TEST_REDIS_CA_FILE`.

```sh
cargo run --locked --example refresh -- reject-expired
cargo run --locked --features periodic --example periodic
cargo run --locked --features commands --example commands
cargo run --locked --features workflow --example workflow
```

| Program | Observable result |
|---|---|
| [Refresh](examples/refresh.rs) | Prints `fresh value = 42`. Try `max-age-ms=5000` to allow bounded fallback. Missing, conflicting, unknown or zero-age options fail before loading. |
| [Periodic](examples/periodic.rs) | After the last observer leaves, the clock triggers a load. Expect `background=9 requests=0 first_read=9` and `actor stopped`. |
| [Commands](examples/commands.rs) | Expect `handoff accepted=<ID> committed=1 rollback=1 pending=0`. The ID confirms local Redis persistence. The journal confirms revision 1. The program also rejects publication by an expired owner. |
| [Workflow](examples/workflow.rs) | Expect `key=batch phase=Completed attempts=3 receipts=2`. Recovery from a failed progress write and a cancelled operation each report `effects=1`. Deadlines use MongoDB server time. |

For [failure cases](examples/commands/faults.rs) and [load samples](examples/commands/load.rs), add two more isolated Redis URLs. Set `TEST_REDIS_NO_AOF_URL` to an instance with AOF disabled and `TEST_REDIS_DENIED_URL` to one with AOF enabled, `noeviction` and `maxmemory 1` byte. These settings deliberately prevent confirmations. Never apply them to a shared instance.

```sh
cargo test --release --locked --all-features --example commands --example workflow -- --ignored --test-threads=1 --nocapture
```

Use release mode to include the fault and contention cases. Check for seven passes, including message takeover and reconciliation. Compare latency in microseconds after warm-up under the same load. All four programs exit on success with status 0. Successful storage runs remove their temporary keys and databases. If interrupted, preserve the output and dispose of the isolated instances after inspection. The [storage workflow](.github/workflows/examples.yml) runs on affected pull requests and checks the exact push commit in a read-only job before publication.

## Upgrade, stop and roll back

1. Existing applications can retain their current dependencies until they opt in. Adopt one operation at a time. Keep the original path available. Review the Git tag, resolved commit in `Cargo.lock`, feature changes and data compatibility before each upgrade. Cargo treats types from different package sources as distinct even at the same version.
2. Test the new path with an isolated copy of existing data. Check duplicates, a lost reply, restart and the old reader. Switch writers only after stopping admission and draining the previous writer.
3. To shut down, stop new work and timers. Refresh has no worker. Await `board.shutdown().await` for snapshots. Stop writes before releasing an unfinished lease with `lease.release().await`. Drain in-flight work and join workers before closing connections.
4. To roll back, keep compatible consumers for queued and pending messages and retain unresolved workflow records. Restore the previous writer only once you can account for accepted work and read the persisted data. Then restore the previous dependency and lockfile when no active code needs the newer version.

## GitHub releases

The [release workflow](.github/workflows/release.yml) uses the package version in the checked commit. A successful `check / push` on the default branch `dev` publishes a prerelease such as `v0.1.1-alpha.7`. The suffix is the source check's run number, so a retry keeps the same tag. A successful push check on `main` publishes the stable tag, for example `v0.1.1`. Use the exact tag in your dependency and check the resolved commit in `Cargo.lock`. Publication goes to [GitHub Releases](https://github.com/ChronoAIProject/chrono-app-runtime/releases) only.

To start a new cycle, set a higher numeric `[package].version` on `dev` and update the corresponding `Cargo.lock` entry with it. Once the stable tag exists, previews for that version stop. The publisher skips superseded pushes, checks the original run and attempt, and refuses to move a tag. After an interrupted publication, rerun the Release workflow for that same check. A matching tag can be reused to finish a missing release. Run `sh tests/release.sh` locally to exercise the publisher with simulated GitHub calls.

## Contribute

For a trusted checkout of this repository, install mise and run `mise trust` and `mise run harness-setup` at the root. On a primary checkout setup installs a user maintenance timer by default. See the [tool guide](.chrono-harness/USAGE.md) for setup options. Register changed inputs and affected checks in [FILEMAP.json](.chrono-harness/FILEMAP.json). Follow the [Rust and Verus instructions](.chrono-harness/TEMPLATE.md#rust-verus).
