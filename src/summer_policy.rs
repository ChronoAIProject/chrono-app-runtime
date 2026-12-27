//! Lifecycle decisions shared by startup, supervision and drain.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub enum Admission {
    Invalid,
    Duplicate,
    Accept,
}

#[cfg_attr(verus_keep_ghost, verus_spec(a => ensures
    (a is Invalid) == empty,
    (a is Duplicate) == (!empty && used),
    (a is Accept) == (!empty && !used),
))]
pub fn admit(empty: bool, used: bool) -> Admission {
    match (empty, used) {
        (true, _) => Admission::Invalid,
        (false, true) => Admission::Duplicate,
        (false, false) => Admission::Accept,
    }
}

pub enum Exit {
    Failed,
    Premature,
    Drained,
}

#[cfg_attr(verus_keep_ghost, verus_spec(e => ensures
    (e is Failed) == !success,
    (e is Drained) == (success && stopping),
    (e is Premature) == (success && !stopping),
))]
pub fn classify(success: bool, stopping: bool) -> Exit {
    match (success, stopping) {
        (false, _) => Exit::Failed,
        (true, false) => Exit::Premature,
        (true, true) => Exit::Drained,
    }
}

pub enum Step {
    RollBack,
    Continue,
    Serve,
}

#[cfg_attr(verus_keep_ghost, verus_spec(s => ensures
    (s is RollBack) == (failed || !ready),
    (s is Continue) == (!failed && ready && remaining > 0),
    (s is Serve) == (!failed && ready && remaining == 0),
))]
pub fn after_start(ready: bool, failed: bool, remaining: usize) -> Step {
    match (ready, failed, remaining) {
        (true, false, 0) => Step::Serve,
        (true, false, _) => Step::Continue,
        _ => Step::RollBack,
    }
}
