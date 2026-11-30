//! Agent detection for MENEL ([ADR-0005](../../docs/adr/0005-agent-session.md) sections 2 to 5).
//!
//! The host feeds a [`Detector`] what it observes per session (process trees, output activity,
//! terminal signals, input, exits) and receives [`DetectorEvent`]s: agents detected, their state
//! changes and attention items. The logic is pure and deterministic: time is always passed in as
//! `now_ms`, nothing here reads a clock, touches the OS or performs I/O.

#![forbid(unsafe_code)]

mod detector;
pub mod replay;
mod template;
pub mod trace;

pub use detector::{Detector, DetectorConfig, DetectorEvent, Proc, Signal};
pub use template::{
    AgentTemplate, Matcher, TEMPLATES_ENV, builtin_templates, merge_templates, parse_templates,
};

/// Environment variable `menel-host` sets in every session it spawns: the session id, so agent
/// hooks can run `menel-cli notify` without `--session`.
pub const SESSION_ENV: &str = "MENEL_SESSION_ID";

#[cfg(test)]
mod tests;
