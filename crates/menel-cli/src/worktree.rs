//! `worktree`: Git worktrees of a session's repository, added by the host (ADR-0023 §4).

use std::time::{Duration, Instant};

use menel_ipc::msg::{ClientMsg, FEATURE_WORKTREE_ADD, GitError, GitErrorKind, HostMsg};
use serde_json::json;

use crate::client::{CliError, Client, Recv, host_error};
use crate::commands::{Io, parse, put, session_id};

/// Longer than the host's own timeout for `git worktree add`.
const ADD_WAIT: Duration = Duration::from_secs(40);

pub(crate) fn cmd_worktree(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    match args.split_first() {
        Some((sub, rest)) if sub == "add" => cmd_add(host, rest, io),
        _ => Err(CliError::usage(
            "`worktree` needs the subcommand `add`; see `menel-cli worktree --help`",
        )),
    }
}

fn cmd_add(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("worktree", args, &["reuse", "json"], &["branch", "base"])?;
    p.exact("worktree", 1)?;
    let session = session_id(&p.pos[0])?;
    let branch = p
        .opt("branch")
        .ok_or_else(|| CliError::usage("`worktree add` needs --branch"))?;
    let base = p.opt("base");
    let mut c = Client::connect(host, "menel-cli")?;
    if !c.features().iter().any(|f| f == FEATURE_WORKTREE_ADD) {
        return Err(CliError::error("the host is too old for worktree add"));
    }
    c.send(ClientMsg::GitWorktreeAdd {
        session,
        branch: branch.to_owned(),
        base: base.map(str::to_owned),
        reuse: p.flag("reuse"),
    })?;
    let deadline = Instant::now() + ADD_WAIT;
    let path = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match c.recv(left) {
            Recv::Msg((_, HostMsg::GitDone { session: s, result })) if s == session => {
                break result.map_err(|e| CliError::error(failure(branch, &e)))?;
            }
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg(_) => {}
            Recv::Timeout => return Err(CliError::error("the host did not answer in time")),
            Recv::Closed => return Err(CliError::error("the host closed the connection")),
        }
    };
    let out = if p.flag("json") {
        let v = json!({
            "session": session.0,
            "branch": branch,
            "base": base,
            "path": path,
        });
        format!("{v}\n")
    } else {
        format!("{path}\n")
    };
    put(io.out, &out)
}

fn failure(branch: &str, e: &GitError) -> String {
    match &e.kind {
        GitErrorKind::BranchExists => {
            format!("branch {branch} already exists; pass --reuse to use it")
        }
        GitErrorKind::PathExists { path } => format!("folder {path} already exists"),
        GitErrorKind::CheckedOutElsewhere { path } => {
            format!("branch {branch} is checked out at {path}")
        }
        _ if !e.message.trim().is_empty() => e.message.trim().to_owned(),
        GitErrorKind::NotFound => format!("{branch} was not found"),
        GitErrorKind::Timeout => "git did not answer in time".to_owned(),
        GitErrorKind::Uncommitted { .. } | GitErrorKind::Failed => "git failed".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_say_what_to_do() {
        let text = |kind, message: &str| {
            failure(
                "b",
                &GitError {
                    kind,
                    message: message.into(),
                },
            )
        };
        assert_eq!(
            text(GitErrorKind::BranchExists, "x"),
            "branch b already exists; pass --reuse to use it"
        );
        assert_eq!(
            text(GitErrorKind::PathExists { path: "/p".into() }, "x"),
            "folder /p already exists"
        );
        assert_eq!(
            text(GitErrorKind::NotFound, "base z not found\n"),
            "base z not found"
        );
        assert_eq!(text(GitErrorKind::Failed, " "), "git failed");
    }
}
