//! Choose one guarantee for each observable result. Importing the crate starts no workers.
//!
//! | Result | Module and type | Feature |
//! |---|---|---|
//! | Read a local value on request | [`refresh::OnDemandRefresh`] | default |
//! | Rebuild a local snapshot on a clock | `periodic::PeriodicSnapshot` | `periodic` |
//! | Save an event and recover its revision | `commands::DurableCommand` | `commands` |
//! | Accept work for later processing | `commands::QueuedCommand` | `commands` |
//! | Publish once in a single lease document | `commands::ExclusiveJob` | `commands` |
//! | Resume ordered external operations | `workflow::RecoverableWorkflow` | `workflow` |
//!
//! A queue ID authorizes an “accepted” response. Wait for a journal revision
//! before reporting “saved”, and verify the read model separately.
#[cfg(feature = "commands")]
pub mod command_policy;
#[cfg(feature = "commands")]
pub mod commands;
#[cfg(feature = "periodic")]
pub mod periodic;
#[cfg(feature = "periodic")]
mod periodic_policy;
pub mod refresh;
mod refresh_policy;
#[cfg(feature = "summer")]
pub mod summer;
#[cfg(feature = "summer")]
mod summer_policy;
#[cfg(feature = "workflow")]
pub mod workflow;
#[cfg(feature = "workflow")]
mod workflow_policy;
