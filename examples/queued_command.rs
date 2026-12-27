//! Report “accepted”. This isolated stream has no writer, so there is no saved revision.
#[path = "support/booking.rs"]
mod booking;
#[path = "support/broker.rs"]
mod broker;

use booking::{reservation, Command, Key};
use chrono_app_runtime::commands::{Accepted, QueuedCommand};
use chrono_kameo_es::{messaging::RedisStream, StoreResult};
use mongodb::bson::oid::ObjectId;

#[tokio::main]
async fn main() -> StoreResult<()> {
    let url = std::env::var("TEST_REDIS_URL")?;
    let client = broker::broker(Some(&url), std::env::var_os("TEST_REDIS_CA_FILE").is_some())?;
    let mut conn = client.get_multiplexed_async_connection().await?;
    broker::preflight(&mut conn).await?;

    let request = reservation(1);
    let key = format!("example:{}:{}", ObjectId::new(), request.key.stream());
    let stream = RedisStream::<Command>::connect(&url, &key).await?;
    let result = QueuedCommand::AcceptRedeliveryAndDelayedVisibility
        .enqueue(&stream, &request)
        .await;
    // Delete only this synthetic stream. A real consumer commits before acknowledging.
    let removed = redis::cmd("DEL")
        .arg(&key)
        .query_async::<u64>(&mut conn)
        .await;
    let receipt: Accepted<Key> = result?;
    assert_eq!(receipt.key, request.key);
    assert!(!receipt.message_id.is_empty());
    assert_eq!(removed?, 1);
    println!("accepted id={} committed=unknown", receipt.message_id);
    Ok(())
}
