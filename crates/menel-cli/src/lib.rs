//! MENEL command-line client library (`menel-cli`).
//!
//! Responsibility: scriptable and interactive access to the session host. [`commands::run`]
//! executes one command line; `main.rs` is a thin wrapper so tests can call it in-process.
//!
//! OS-specific code: NOT allowed (ADR-006); crossterm hides the platform differences.
#![forbid(unsafe_code)]

pub mod attach;
pub mod calibrate;
pub mod client;
pub mod commands;
pub mod format;
mod setup;
mod update;
mod wait;
pub mod workspace;
mod worktree;
