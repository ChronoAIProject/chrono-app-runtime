//! Full interruption and recovery rehearsal. For one receipt lookup,
//! run recoverable_workflow instead.
#[path = "../tests/storage/workflow.rs"]
mod recovery;

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    recovery::run()
}
