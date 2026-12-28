use chrono_app_runtime::summer::{Running, RuntimePlugin, WorkResult, Worker};
use std::{sync::Arc, time::Duration};
use summer::{plugin::MutableComponentRegistry, App};
use tokio::sync::{Notify, Semaphore};

const LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone)]
struct Input(Arc<Semaphore>);
#[derive(Clone)]
struct Mirror(Arc<Semaphore>);

async fn consume(input: Input, worker: Worker) -> WorkResult {
    let stop = worker.ready();
    stop.cancelled().await;
    input.0.add_permits(1);
    Ok(())
}

async fn build(plugin: RuntimePlugin, value: Input) -> Arc<App> {
    let mut b = App::new();
    b.use_config_str("[logger]\nlevel = \"warn\"");
    plugin.install(&mut b).unwrap();
    b.add_component(value);
    b.build().await.unwrap()
}

#[tokio::test]
async fn partial_start_rolls_back_ready_workers() {
    let count = Arc::new(Semaphore::new(0));
    let plan = RuntimePlugin::new()
        .task("first", consume)
        .task("second", |_: Input, _| async {
            Err("startup rejected".into())
        });
    let app = build(plan, Input(count.clone())).await;
    assert_eq!(count.available_permits(), 0);
    let err = Running::start(&app, LIMIT, LIMIT).await.err().unwrap();
    assert!(err.to_string().contains("startup rejected"), "{err}");
    assert_eq!(count.available_permits(), 1);
    assert!(Running::start(&app, LIMIT, LIMIT).await.is_err());
}

#[tokio::test]
async fn rejects_conflicts_and_resolves_all_inputs_before_spawn() {
    let mut b = App::new();
    assert!(RuntimePlugin::new()
        .task(" ", consume)
        .install(&mut b)
        .is_err());
    assert!(RuntimePlugin::new()
        .task("a", consume)
        .task("a", consume)
        .install(&mut b)
        .is_err());
    RuntimePlugin::new().install(&mut b).unwrap();
    assert!(RuntimePlugin::new().install(&mut b).is_err());

    let count = Arc::new(Semaphore::new(0));
    let plan = RuntimePlugin::new()
        .task("first", |i: Input, _| async move {
            i.0.add_permits(1);
            Ok(())
        })
        .task("other", |_: Mirror, _| async { Ok(()) });
    let app = build(plan, Input(count.clone())).await;
    let error = Running::start(&app, LIMIT, LIMIT).await.err().unwrap();
    assert!(error.to_string().contains("other: missing component"));
    assert_eq!(count.available_permits(), 0);
}

#[tokio::test]
async fn separate_apps_and_resources_stop_independently() {
    let a = Arc::new(Semaphore::new(0));
    let mirror = Arc::new(Semaphore::new(0));
    let b = Arc::new(Semaphore::new(0));
    let mut builder = App::new();
    builder
        .use_config_str("[logger]\nlevel = \"warn\"")
        .add_component(Input(a.clone()))
        .add_component(Mirror(mirror.clone()));
    RuntimePlugin::new()
        .task("a", consume)
        .task("mirror", |m: Mirror, worker| consume(Input(m.0), worker))
        .install(&mut builder)
        .unwrap();
    let first = builder.build().await.unwrap();
    let second = build(RuntimePlugin::new().task("b", consume), Input(b.clone())).await;
    let mut left = Running::start(&first, LIMIT, LIMIT).await.unwrap();
    let mut right = Running::start(&second, LIMIT, LIMIT).await.unwrap();
    left.shutdown().await.unwrap();
    assert!(left
        .shutdown()
        .await
        .unwrap_err()
        .to_string()
        .contains("already stopped"));
    assert_eq!(
        (
            a.available_permits(),
            mirror.available_permits(),
            b.available_permits()
        ),
        (1, 1, 0)
    );
    right.shutdown().await.unwrap();
    assert_eq!(b.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn empty_plan_has_no_work_or_failure() {
    let app = build(RuntimePlugin::new(), Input(Arc::new(Semaphore::new(0)))).await;
    let mut running = Running::start(&app, LIMIT, LIMIT).await.unwrap();
    assert!(tokio::time::timeout(LIMIT, running.failed()).await.is_err());
    running.shutdown().await.unwrap();
}

#[tokio::test]
async fn successful_early_return_is_a_failure() {
    let plan = RuntimePlugin::new().task("early", |_: Input, worker| async {
        let _ = worker.ready();
        Ok(())
    });
    let app = build(plan, Input(Arc::new(Semaphore::new(0)))).await;
    let err = Running::start(&app, LIMIT, LIMIT).await.err().unwrap();
    assert!(err.to_string().contains("early: unexpected exit"));
}

#[tokio::test]
async fn errors_and_panics_reach_the_host_while_siblings_still_drain() {
    for panic in [false, true] {
        let count = Arc::new(Semaphore::new(0));
        let notify = Arc::new(Notify::new());
        let wait = notify.clone();
        let plan = RuntimePlugin::new().task("sibling", consume).task(
            "worker",
            move |_: Input, worker| async move {
                let _stop = worker.ready();
                wait.notified().await;
                assert!(!panic, "failed callback");
                Err("reader unavailable".into())
            },
        );
        let app = build(plan, Input(count.clone())).await;
        let mut running = Running::start(&app, LIMIT, LIMIT).await.unwrap();
        notify.notify_one();
        let err = tokio::time::timeout(LIMIT, running.failed())
            .await
            .unwrap()
            .to_string();
        assert!(
            err.contains(if panic {
                "failed callback"
            } else {
                "worker: reader unavailable"
            }),
            "{err}"
        );
        running.shutdown().await.unwrap();
        assert_eq!(count.available_permits(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn startup_timeout_aborts_and_joins_uncooperative_work() {
    let gate = Arc::new(Semaphore::new(1));
    let plan = RuntimePlugin::new().task("hang", |i: Input, worker| async move {
        let _held = i.0.acquire().await?;
        let _keep = worker;
        std::future::pending().await
    });
    let app = build(plan, Input(gate.clone())).await;
    let err = Running::start(&app, LIMIT, LIMIT)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("hang: readiness timeout") && err.contains("rollback: shutdown timeout"),
        "{err}"
    );
    assert_eq!(gate.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn interrupted_drain_cannot_extend_the_shutdown_deadline() {
    let gate = Arc::new(Semaphore::new(1));
    let plan = RuntimePlugin::new().task("hang", |i: Input, worker| async move {
        let _held = i.0.acquire().await?;
        worker.ready().cancelled().await;
        std::future::pending().await
    });
    let app = build(plan, Input(gate.clone())).await;
    let mut running = Running::start(&app, LIMIT, LIMIT).await.unwrap();
    assert_eq!(gate.available_permits(), 0);
    let start = tokio::time::Instant::now();
    assert!(tokio::time::timeout(LIMIT / 2, running.shutdown())
        .await
        .is_err());
    let err = running.shutdown().await.unwrap_err();
    assert!(err.to_string().contains("shutdown timeout"));
    assert_eq!(start.elapsed(), LIMIT);
    assert_eq!(gate.available_permits(), 1);
}

#[tokio::test]
async fn draining_waits_for_in_flight_work() {
    let gate = Arc::new(Semaphore::new(0));
    let stopped = Arc::new(Notify::new());
    let seen = stopped.clone();
    let plan = RuntimePlugin::new().task("pending", move |i: Input, worker| async move {
        worker.ready().cancelled().await;
        seen.notify_one();
        i.0.acquire().await?.forget();
        Err("commit unknown".into())
    });
    let app = build(plan, Input(gate.clone())).await;
    let mut running = Running::start(&app, LIMIT, LIMIT).await.unwrap();
    let mut drain = std::pin::pin!(running.shutdown());
    tokio::select! {
        _ = stopped.notified() => (),
        _ = &mut drain => panic!("returned before the in-flight callback finished"),
    }
    gate.add_permits(1);
    assert!(drain
        .await
        .unwrap_err()
        .to_string()
        .contains("pending: commit unknown"));
    assert_eq!(gate.available_permits(), 0);
}

#[tokio::test]
async fn cancelled_starter_and_dropped_owner_release_every_task() {
    for start in [false, true] {
        let gate = Arc::new(Semaphore::new(1));
        let began = Arc::new(Notify::new());
        let seen = began.clone();
        let plan = RuntimePlugin::new().task("cancel", move |i: Input, worker| async move {
            let _held = i.0.acquire().await?;
            seen.notify_one();
            if start {
                worker.ready().cancelled().await;
            } else {
                std::future::pending::<()>().await;
            }
            Ok(())
        });
        let app = build(plan, Input(gate.clone())).await;
        if start {
            drop(Running::start(&app, LIMIT, LIMIT).await.unwrap());
        } else {
            tokio::select! {
                _ = began.notified() => (),
                _ = Running::start(&app, LIMIT, LIMIT) => panic!("premature startup"),
            }
        }
        tokio::time::timeout(LIMIT, gate.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
    }
}
