//! Publish a result in the same document that checks the current lease.
#[path = "support/database.rs"]
mod database;

use chrono_app_runtime::commands::ExclusiveJob;
use chrono_kameo_es::StoreResult;
use mongodb::{
    bson::{doc, Document},
    Database,
};
use std::num::NonZeroU32;

async fn publish(db: &Database) -> StoreResult<()> {
    let key = "tenant/1/report/7";
    let lease_ms = NonZeroU32::new(30_000).ok_or("invalid lease")?;
    let job = || ExclusiveJob::PauseWritesOnLostOwnership { lease_ms };
    let old = job().acquire(db, "jobs", key).await?.ok_or("busy")?;
    assert!(old.release().await?);
    let current = job().acquire(db, "jobs", key).await?.ok_or("busy")?;
    assert!(!old.publish(doc! {"seats": 3}).await?);
    assert!(current.publish(doc! {"seats": 2}).await?);

    let row = db
        .collection::<Document>("jobs")
        .find_one(doc! {"_id": key})
        .await?
        .ok_or("no publication")?;
    let seats = row.get_document("result")?.get_i32("seats")?;
    assert_eq!(seats, 2);
    println!("previous_owner=rejected published_seats={seats}");
    Ok(())
}

#[tokio::main]
async fn main() -> StoreResult<()> {
    database::isolated(publish).await
}
