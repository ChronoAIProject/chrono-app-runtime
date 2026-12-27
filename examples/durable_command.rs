//! Report “saved” only after the journal confirms this reservation.
#[path = "support/booking.rs"]
mod booking;
#[path = "support/database.rs"]
mod database;
#[path = "support/ledger.rs"]
mod ledger;

use booking::{reservation, Key};
use chrono_app_runtime::commands::{Committed, DurableCommand};
use chrono_kameo_es::{Journal, StoreResult};
use ledger::Ledger;
use mongodb::Database;

async fn save(db: &Database) -> StoreResult<()> {
    let request = reservation(1);
    let journal = Journal::mongo(db, &request.key.stream())?;
    let mut writer = DurableCommand::WaitForCommitOrReportUnknown.open::<Ledger>(journal.clone());

    let saved: Committed<Key> = writer.commit(&request, Ledger::history).await?;
    let retry = writer.commit(&request, Ledger::history).await?;
    let (stored, _) = journal.restore::<Ledger>().await?;
    assert_eq!(saved, retry);
    assert_eq!(saved.key, request.key);
    assert_eq!((saved.revision, stored.revision), (1, 1));
    assert_eq!(stored.state.reserved, Some(request));
    println!("saved revision={} retry={}", saved.revision, retry.revision);
    Ok(())
}

#[tokio::main]
async fn main() -> StoreResult<()> {
    database::isolated(save).await
}
