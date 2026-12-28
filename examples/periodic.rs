//! A local, rebuildable view. Each replica can refresh even when nobody reads.
use chrono_app_runtime::periodic::{
    Audience, Completion, PeriodicSnapshot, PeriodicTradeoff, ReadError,
};
use std::{
    error::Error,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Notify;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

async fn exercise() -> Result<()> {
    let input = Arc::new(AtomicU64::new(7));
    let source = input.clone();
    let refreshing = Arc::new(Notify::new());
    let observed = refreshing.clone();
    let board = PeriodicSnapshot::start(
        Duration::from_millis(250),
        PeriodicTradeoff::SkipIntermediateWithin(Duration::from_secs(1)),
        Audience::Always,
        || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64
        },
        move |_| {
            let revision = source.load(Ordering::SeqCst);
            if revision == 9 {
                observed.notify_one();
            }
            async move { Some((revision, revision)) }
        },
    )?;
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        let mut events = board.subscribe().ok_or("actor unavailable")?;
        events
            .wait_for(|event| *event == Completion::Published(7))
            .await?;
        drop(events);
        input.store(9, Ordering::SeqCst);
        // No subscriber, invalidation or read can trigger this load.
        refreshing.notified().await;
        let mut events = board.subscribe().ok_or("actor unavailable")?;
        events
            .wait_for(|event| *event == Completion::Published(9))
            .await?;
        let current = board.read().await.map_err(|_| "snapshot unavailable")?;
        if current.stale || current.snapshot.revision != 9 || current.snapshot.value != 9 {
            return Err("the first read missed the background publication".into());
        }
        println!(
            "background=9 requests=0 first_read={}",
            current.snapshot.value
        );
        Result::Ok(())
    })
    .await;
    board.shutdown().await;
    assert!(matches!(board.read().await, Err(ReadError::Stopped)));
    result??;
    println!("actor stopped");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    exercise().await
}

#[tokio::test]
async fn refreshes_without_readers_then_stops() -> Result<()> {
    exercise().await
}
