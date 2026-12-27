//! Reconcile the original step after losing the provider's reply.
#[path = "support/clock.rs"]
mod clock;
#[path = "support/database.rs"]
mod database;

use chrono_app_runtime::workflow::{
    Effect, Evidence, Phase, RecoverableWorkflow, WorkflowTradeoff,
};
use mongodb::Database;
use std::{
    collections::HashMap,
    num::{NonZeroU16, NonZeroU32},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn recover(db: &Database) -> Result<()> {
    let run = RecoverableWorkflow::new(
        db,
        "tenant/provider",
        WorkflowTradeoff::PauseUntilReconciled {
            timeout_ms: NonZeroU32::new(100).ok_or("invalid timeout")?,
            max_retries: 0,
        },
    )
    .await?;
    let key = "report/7";
    run.register(key, "immutable-plan-v1", NonZeroU16::MIN)
        .await?;

    // A provider records a receipt by operation and step. The send loses its reply.
    let mut provider = HashMap::new();
    let step = |p: &chrono_app_runtime::workflow::Progress| {
        (
            p.operation.scope.clone(),
            p.operation.key.clone(),
            p.receipts.len(),
        )
    };
    let pending = run
        .drive(
            key,
            async |p| {
                provider.insert(step(p), "receipt-7");
                Effect::Unknown
            },
            async |_| Evidence::Observed(Effect::Unknown),
        )
        .await?;
    assert_eq!(pending.phase, Phase::Unknown);
    clock::on_due(db, &pending).await?;

    run.drive(
        key,
        async |_| Effect::Unknown,
        async |p| {
            Evidence::Observed(match provider.get(&step(p)) {
                Some(receipt) => Effect::Applied((*receipt).into()),
                None => Effect::Unknown,
            })
        },
    )
    .await?;
    let saved = run.progress(key).await?;
    assert_eq!(saved.phase, Phase::Completed);
    assert_eq!((saved.attempt, saved.receipts.len()), (1, 1));
    assert_eq!(saved.receipts[0].reference, "receipt-7");
    println!(
        "unknown -> completed sends={} receipts={}",
        saved.attempt,
        saved.receipts.len()
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    database::isolated(recover).await
}
