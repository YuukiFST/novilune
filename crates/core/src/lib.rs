//! Finds and removes temporary and regenerable files on Windows.
//!
//! The flow is always the same: [`catalog::discover`] lists the items that
//! exist on this machine, [`scan::measure`] sizes them without touching
//! anything, and [`clean::clean`] removes the ones the user kept selected.

pub mod accessibility;
pub mod catalog;
pub mod clean;
pub mod disk;
mod drivers;
pub mod elevation;
mod folder;
pub mod format;
pub mod guard;
mod handle;
pub mod model;
pub mod paths;
mod plan;
mod pool;
mod processes;
pub mod projects;
pub mod scan;
pub mod store;
mod sweep;
mod tips;
mod tools;
mod walk;
mod win;
