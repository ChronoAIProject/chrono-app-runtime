use super::Result;
use chrono_app_runtime::workflow::Progress;
use mongodb::{bson::doc, Database};
use std::time::Duration;

// MongoDB compares due and quota deadlines with $$NOW. A local VM's clock
// can differ from the host's by more than the simulated retry window.
pub async fn server_time(db: &Database) -> Result<i64> {
    let hello = db.run_command(doc! {"hello": 1}).await?;
    Ok(hello.get_datetime("localTime")?.timestamp_millis())
}

pub async fn on_due(db: &Database, p: &Progress) -> Result<()> {
    let left = (p.due.timestamp_millis() - server_time(db).await?).max(0);
    tokio::time::sleep(Duration::from_millis(left as u64 + 2)).await;
    Ok(())
}
