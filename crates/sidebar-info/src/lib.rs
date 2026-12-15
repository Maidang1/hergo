//! Read-only local Git and listening-port metadata, collected off the UI thread.
//! A [`Collector`] refreshes every five seconds and cancels obsolete generations.
mod collector;
pub mod command;
mod directories;
pub mod git;
mod model;
mod process;

pub use collector::{COLLECTION_TIMEOUT, Collector, REFRESH_INTERVAL, collect_once};
pub use model::*;
pub use process::ProcessInfo;

#[cfg(test)]
mod tests;
