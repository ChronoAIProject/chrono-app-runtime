//! Register work while building an application, start it once and drain it explicitly.
//!
//! The host owns signals, listeners and business policy. The plugin never calls
//! App::global, installs schedulers or creates connections. Give each resource a
//! distinct component type and bind the operation's tradeoff in the worker.
//! Workers must yield during I/O and own their child resources. A timeout aborts
//! cancellable futures. It cannot interrupt blocking code or undo external effects.
use crate::summer_policy::{self as policy, Admission, Exit, Step};
use std::{
    any::type_name,
    collections::HashSet,
    error::Error,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use summer::{
    app::AppBuilder,
    plugin::{ComponentRegistry, MutableComponentRegistry, Plugin},
    App,
};
use tokio::{
    sync::{oneshot, watch},
    task::JoinSet,
    time::{self, Instant},
};

pub type WorkError = Box<dyn Error + Send + Sync>;
pub type WorkResult = Result<(), WorkError>;
type Job = Pin<Box<dyn Future<Output = WorkResult> + Send>>;
type Launch = Box<dyn FnOnce(Worker) -> Job + Send>;

type Resolve = Box<dyn FnOnce(&App) -> Result<Launch, WorkError> + Send>;

struct Task {
    name: &'static str,
    resolve: Resolve,
}

#[derive(Clone)]
struct Plan(Arc<Mutex<Option<Vec<Task>>>>);

struct Native(Plan);

#[summer::async_trait]
impl Plugin for Native {
    // verus-boundary f0252f06de50e60ecadf2ae43f5eafbe0e4559831362e5c5a4490d2a0d0ef642 Hands a private per-builder component to Summer without calling user work.
    async fn build(&self, app: &mut AppBuilder) {
        app.add_component(self.0.clone());
    }
}

/// A single plan per Summer app. Multiple tasks may use the same component.
#[derive(Default)]
pub struct RuntimePlugin(Vec<Task>);

impl RuntimePlugin {
    // verus-boundary 046900df16a4c0edb3e2664d3decb71ca69aed927fae5ce213607efc47f3f4cf Allocates the initially empty vector of typed Summer registrations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve a Summer component by type and start the callback only after
    /// all lookups succeed. Use newtypes for distinct instances of the same type.
    // verus-boundary 7278198f661b30c98d71155b1a8962a26677acd3ad552f705acd00cd617dbb21 Erases callback types while preserving Summer's typed lookup and lazy invocation.
    pub fn task<C, F, Fut>(mut self, name: &'static str, work: F) -> Self
    where
        C: Clone + Send + Sync + 'static,
        F: FnOnce(C, Worker) -> Fut + Send + 'static,
        Fut: Future<Output = WorkResult> + Send + 'static,
    {
        self.0.push(Task {
            name,
            resolve: Box::new(move |app| {
                let input = app
                    .get_component::<C>()
                    .ok_or_else(|| format!("{name}: missing component {}", type_name::<C>()))?;
                Ok(Box::new(move |worker| {
                    Box::pin(async move { work(input, worker).await })
                }))
            }),
        });
        self
    }

    /// Validate names before calling Summer's infallible plugin API.
    // verus-boundary 34b17f4cf5556ea645326d1a32789e9e311ff706169a3cd61073985a5119c66a Reads Summer's plugin registry, checks string identities via admit and installs one private plugin.
    pub fn install(self, builder: &mut AppBuilder) -> WorkResult {
        if builder.is_plugin_added::<Native>() {
            return Err("runtime plugin already installed".into());
        }
        let mut names = HashSet::new();
        for task in &self.0 {
            let name = task.name;
            match policy::admit(name.trim().is_empty(), !names.insert(name)) {
                Admission::Invalid => return Err("empty task name".into()),
                Admission::Duplicate => return Err(format!("duplicate task {name}").into()),
                Admission::Accept => (),
            }
        }
        builder.add_plugin(Native(Plan(Arc::new(Mutex::new(Some(self.0))))));
        Ok(())
    }
}

/// Startup capability consumed exactly once after the worker's own readiness check.
pub struct Worker {
    ready: oneshot::Sender<()>,
    stop: Stop,
}

impl Worker {
    /// Acknowledge readiness and retain the host's cancellation signal.
    // verus-boundary 7fb205309c20d5aead8d62ef89b3d094d5a1f2d1b5aebbb943c99eb3705ae1ec Sends the Tokio readiness acknowledgment, including when the starter has been cancelled.
    pub fn ready(self) -> Stop {
        let _ = self.ready.send(());
        self.stop
    }
}

pub struct Stop(watch::Receiver<()>);

impl Stop {
    /// Pass this future to a native consumer that stops taking new work and drains.
    // verus-boundary 8d3dbf559c33e302eec02edc1aea321878041dcbe7bcf42692fd6e6d78205231 Waits for a Tokio watch change or closure, both of which request stop.
    pub async fn cancelled(mut self) {
        let _ = self.0.changed().await;
    }
}

/// Drop aborts the owned Tokio tasks. Always await shutdown for a drain receipt.
#[must_use = "retain the supervisor until shutdown"]
pub struct Running {
    stop: watch::Sender<()>,
    tasks: JoinSet<WorkResult>,
    grace: Duration,
    deadline: Option<Instant>,
    stopped: bool,
}

impl Running {
    /// Consume this app's plan, allowing one startup budget for all workers.
    /// On failure signal and join every task already started.
    // verus-boundary bd8c1c2fb8bdb44ec2b305922347a9b8847b53442d6c737582cdec2d212ac352 Takes the app's plan once, resolves all typed dependencies and joins any rollback under Tokio deadlines.
    pub async fn start(app: &App, startup: Duration, grace: Duration) -> Result<Self, WorkError> {
        let plan = app
            .get_component::<Plan>()
            .ok_or("missing runtime plugin")?;
        let tasks = plan
            .0
            .lock()
            .map_err(|_| "runtime plan unavailable")?
            .take()
            .ok_or("runtime already started")?;
        let mut bound = Vec::with_capacity(tasks.len());
        for task in tasks {
            bound.push((task.name, (task.resolve)(app)?));
        }
        let mut running = Self {
            stop: watch::Sender::new(()),
            tasks: JoinSet::new(),
            grace,
            deadline: None,
            stopped: false,
        };
        let until = Instant::now() + startup;
        let mut tasks = bound.into_iter();
        while let Some((name, launch)) = tasks.next() {
            let result = running.launch(name, launch, until).await;
            let early = running.tasks.try_join_next();
            match policy::after_start(result.is_ok(), early.is_some(), tasks.len()) {
                Step::Serve => break,
                Step::Continue => continue,
                Step::RollBack => {
                    let failure = match result {
                        Err(error) => error,
                        Ok(()) => Self::unexpected(early),
                    };
                    return match running.shutdown().await {
                        Ok(()) => Err(failure),
                        Err(e) => Err(format!("{failure}, rollback: {e}").into()),
                    };
                }
            }
        }
        Ok(running)
    }

    // verus-boundary cc152e06f651b3ccbdfd027869fa2482b8a16ab52cf37f4131f81e30939f70e0 Races an explicit readiness notification with supervised task exits and the absolute startup deadline.
    async fn launch(&mut self, name: &'static str, launch: Launch, until: Instant) -> WorkResult {
        let (ready, mut started) = oneshot::channel();
        let stop = Stop(self.stop.subscribe());
        let stopping = self.stop.subscribe();
        self.tasks.spawn(async move {
            let result = launch(Worker { ready, stop }).await;
            match policy::classify(result.is_ok(), stopping.has_changed().unwrap_or(true)) {
                Exit::Failed => result.map_err(|e| format!("{name}: {e}").into()),
                Exit::Premature => Err(format!("{name}: unexpected exit").into()),
                Exit::Drained => Ok(()),
            }
        });
        tokio::select! {
            biased;
            exit = self.tasks.join_next() => Err(Self::unexpected(exit)),
            _ = time::sleep_until(until) => Err(format!("{name}: readiness timeout").into()),
            Ok(()) = &mut started => Ok(()),
        }
    }

    // verus-boundary 0636c02ccfb1f9252d3b752a2602d07cd003702f46c2d6d84ca078f03395e93c Preserves the task's reported failure or Tokio JoinError for the host.
    fn unexpected(exit: Option<Result<WorkResult, tokio::task::JoinError>>) -> WorkError {
        match exit {
            Some(Ok(Err(e))) => e,
            Some(Err(e)) => e.into(),
            _ => "unexpected worker exit".into(),
        }
    }

    /// Cancel-safe in a host select. An empty plan waits only for host shutdown.
    /// After a failure the host must still call shutdown to collect the other tasks.
    // verus-boundary feb2de6c2158b33c994a4960790abe48cd2237071ee4822f50215122e8432a7b Waits on the owned Tokio join set without registering global signals.
    pub async fn failed(&mut self) -> WorkError {
        if self.tasks.is_empty() {
            return std::future::pending().await;
        }
        Self::unexpected(self.tasks.join_next().await)
    }

    /// Signal stop once and wait for in-flight work. A timeout aborts and joins
    /// the remainder and reports unresolved work. A repeated stop is an error.
    // verus-boundary 4a745906005780594aa4cf5745e4d12308df54a62ca488f61c7c8d5903328678 Sends the watch notification and drains the JoinSet against one non-renewable deadline, reaping aborted tasks.
    pub async fn shutdown(&mut self) -> WorkResult {
        if self.stopped {
            return Err("runtime already stopped".into());
        }
        let deadline = *self.deadline.get_or_insert_with(|| {
            self.stop.send_replace(());
            Instant::now() + self.grace
        });
        let mut result = Ok(());
        while !self.tasks.is_empty() {
            match time::timeout_at(deadline, self.tasks.join_next()).await {
                Ok(Some(Ok(Ok(())))) => (),
                Ok(other) => {
                    result = result.and(Err(Self::unexpected(other)));
                }
                Err(_) => {
                    self.tasks.shutdown().await;
                    result = Err("shutdown timeout: work may be unresolved".into());
                }
            }
        }
        self.stopped = true;
        result
    }
}
