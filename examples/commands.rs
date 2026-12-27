//! Full handoff and rollback rehearsal. For one choice, run durable_command,
//! queued_command or exclusive_job instead.
#[path = "../tests/storage/commands.rs"]
mod exercise;

#[tokio::main]
async fn main() -> chrono_kameo_es::StoreResult<()> {
    exercise::run().await
}
