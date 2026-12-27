use super::*;

/// One warm-up round and two recorded rounds per competing-worker count.
/// Measure from wake-up of a due operation until the completed read, excluding
/// the deliberate probe delay. A failed reconciliation invalidates the run.
async fn measure(db: &Database) -> Result<()> {
    let a = worker(db, "tenant", 0).await?;
    let b = worker(db, "tenant", 0).await?;
    let remote = Provider::default();
    for workers in [1, 2] {
        for round in 0..=2 {
            let n = if round == 0 { 8 } else { 100 };
            let mut keys = Vec::with_capacity(n);
            for id in 0..n {
                let key = format!("sample-{workers}-{round}-{id}");
                a.register(&key, INPUT, NonZeroU16::MIN).await?;
                let p = a
                    .drive(
                        &key,
                        async |p| {
                            remote.apply(p, false);
                            Effect::Unknown
                        },
                        no_probe,
                    )
                    .await?;
                if id + 1 == n {
                    on_due(db, &p).await?;
                }
                keys.push(key);
            }
            let mut samples = Vec::with_capacity(n);
            let start = Instant::now();
            for key in keys {
                let begin = Instant::now();
                let probe = async |p: &Progress| remote.probe(p).await;
                if workers == 1 {
                    a.drive(&key, no_send, probe).await?;
                } else {
                    tokio::try_join!(a.drive(&key, no_send, probe), b.drive(&key, no_send, probe))?;
                }
                let p = a.progress(&key).await?;
                samples.push(begin.elapsed().as_micros());
                assert_eq!(
                    (p.phase, p.attempt, p.receipts.len()),
                    (Phase::Completed, 1, 1)
                );
                assert_eq!(remote.counts(&key, 0), (1, 1));
            }
            let elapsed = start.elapsed().as_micros();
            if round > 0 {
                println!("workers={workers} round={round} samples_us={samples:?}");
                samples.sort_unstable();
                println!("workers={workers} round={round} count={n} losses=0 duplicates=0 elapsed_us={elapsed} p50_us={} p95_us={} p99_us={}",samples[49],samples[94],samples[98]);
            }
        }
    }
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "measures recovery against a disposable TEST_MONGODB_URI"]
async fn measure_reconciliation() -> Result<()> {
    tokio::task::LocalSet::new()
        .run_until(isolated(measure))
        .await
}
