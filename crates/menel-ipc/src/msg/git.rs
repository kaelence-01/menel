//! Git types of the host/client protocol, behind the `"git"` feature (ADR-0014).

use serde::{Deserialize, Serialize};

/// State of the repository a session's folder belongs to. Paths are as the session sees them
/// (a WSL path for a WSL session).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitInfo {
    /// Top-level folder of the working tree.
    pub root: String,
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Short commit hash of HEAD.
    pub head: String,
    /// Upstream branch, such as `origin/main`.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed plus untracked files.
    pub changed: u32,
    /// A linked worktree, not the main one.
    pub linked: bool,
}

/// A local branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBranch {
    pub name: String,
    /// Checked out in the session's own working tree.
    pub current: bool,
    /// Path of the worktree that has it checked out, if any.
    pub worktree: Option<String>,
}

/// A worktree of the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitWorktree {
    pub path: String,
    /// `None` when detached.
    pub branch: Option<String>,
    /// Short commit hash of its HEAD.
    pub head: String,
    /// The main worktree, not a linked one.
    pub main: bool,
}

/// Why a Git request failed, so the UI can offer the right next step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitErrorKind {
    /// The switch was refused because the working tree has changes; MENEL never stashes.
    Uncommitted {
        changed: u32,
    },
    /// The branch is checked out in another worktree, at `path`.
    CheckedOutElsewhere {
        path: String,
    },
    /// The branch or the repository does not exist.
    NotFound,
    Timeout,
    /// Any other git failure; `message` has git's own text.
    Failed,
    /// Only sent in answer to `GitWorktreeAdd`.
    BranchExists,
    /// The folder for the new worktree is taken. Only sent in answer to `GitWorktreeAdd`.
    PathExists {
        path: String,
    },
}

/// Failure of `GitSwitch`, `GitWorktree` or `GitWorktreeAdd`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitError {
    pub kind: GitErrorKind,
    pub message: String,
}
