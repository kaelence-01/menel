//! Per-session Git job queue (ADR-0014 §2 and §4): at most one job runs at a time, the rest wait
//! here and requests of the same kind are merged. Pure bookkeeping: the registry starts the
//! worker thread and delivers the answers.

use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use menel_ipc::msg::git::{GitBranch, GitError, GitInfo, GitWorktree};

use super::run::{self, MAX_OUTPUT};
use crate::backend::{ExecRequest, SessionHandle};
use crate::registry::ClientId;

/// A status answer younger than this is served again without running git.
pub(crate) const CACHE_TTL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Job {
    /// Answered to every client.
    Status,
    Branches {
        clients: BTreeSet<ClientId>,
    },
    Switch {
        client: ClientId,
        branch: String,
    },
    Worktree {
        client: ClientId,
        branch: String,
    },
    WorktreeAdd {
        client: ClientId,
        branch: String,
        base: Option<String>,
        reuse: bool,
    },
}

pub(crate) enum Outcome {
    Status(Result<Option<GitInfo>, GitError>),
    Branches {
        local: Vec<GitBranch>,
        remote: Vec<String>,
        worktrees: Vec<GitWorktree>,
    },
    /// Result of a switch, a worktree or a worktree add.
    Done(Result<String, GitError>),
}

/// Runs `job` on the calling thread, which must not be the core's.
pub(crate) fn execute(handle: &dyn SessionHandle, cwd: &str, job: &Job) -> Outcome {
    let exec = |argv, timeout| {
        handle.exec(&ExecRequest {
            argv,
            cwd: cwd.to_owned(),
            timeout,
            max_output: MAX_OUTPUT,
        })
    };
    match job {
        Job::Status => Outcome::Status(run::status(&exec)),
        Job::Branches { .. } => {
            let (local, remote, worktrees) = run::branches(&exec);
            Outcome::Branches {
                local,
                remote,
                worktrees,
            }
        }
        Job::Switch { branch, .. } => Outcome::Done(run::switch(&exec, branch)),
        Job::Worktree { branch, .. } => Outcome::Done(run::worktree(&exec, branch)),
        Job::WorktreeAdd {
            branch,
            base,
            reuse,
            ..
        } => Outcome::Done(run::worktree_add(&exec, branch, base.as_deref(), *reuse)),
    }
}

/// Git state the registry keeps per session.
#[derive(Default)]
pub(crate) struct Queue {
    /// Id of the job in flight.
    running: Option<u64>,
    pending: VecDeque<Job>,
    last_status: Option<(Instant, Option<GitInfo>)>,
    /// Folder the session was spawned in, for sessions that never reported one.
    pub(crate) spawn_cwd: Option<String>,
}

impl Queue {
    pub(crate) fn new(spawn_cwd: Option<String>) -> Self {
        Self {
            spawn_cwd,
            ..Self::default()
        }
    }

    pub(crate) fn push_status(&mut self) {
        if !self.pending.contains(&Job::Status) {
            self.pending.push_back(Job::Status);
        }
    }

    /// The status that follows a switch or a worktree runs next, ahead of anything queued.
    pub(crate) fn push_status_first(&mut self) {
        self.pending.retain(|j| *j != Job::Status);
        self.pending.push_front(Job::Status);
    }

    pub(crate) fn push_branches(&mut self, client: ClientId) {
        for job in &mut self.pending {
            if let Job::Branches { clients } = job {
                clients.insert(client);
                return;
            }
        }
        self.pending.push_back(Job::Branches {
            clients: BTreeSet::from([client]),
        });
    }

    /// Switches and worktrees are never merged or reordered.
    pub(crate) fn push_change(&mut self, job: Job) {
        self.pending.push_back(job);
    }

    /// A client that left gets no listing; its switches and worktrees still run.
    pub(crate) fn drop_client(&mut self, client: ClientId) {
        for job in &mut self.pending {
            if let Job::Branches { clients } = job {
                clients.remove(&client);
            }
        }
        self.pending
            .retain(|j| !matches!(j, Job::Branches { clients } if clients.is_empty()));
    }

    pub(crate) fn pop(&mut self) -> Option<Job> {
        if self.running.is_some() {
            return None;
        }
        self.pending.pop_front()
    }

    pub(crate) fn start(&mut self, job: u64) {
        self.running = Some(job);
    }

    /// `false` when `job` is not the one in flight (a stale answer).
    pub(crate) fn finish(&mut self, job: u64) -> bool {
        if self.running == Some(job) {
            self.running = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn store_status(&mut self, now: Instant, info: Option<GitInfo>) {
        self.last_status = Some((now, info));
    }

    pub(crate) fn invalidate(&mut self) {
        self.last_status = None;
    }

    /// The last status, however old: what a slow repository keeps showing.
    pub(crate) fn last_known(&self) -> Option<Option<GitInfo>> {
        self.last_status.as_ref().map(|(_, i)| i.clone())
    }

    pub(crate) fn fresh_status(&self, now: Instant) -> Option<Option<GitInfo>> {
        self.last_status
            .as_ref()
            .filter(|(t, _)| now.saturating_duration_since(*t) < CACHE_TTL)
            .map(|(_, i)| i.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(branch: &str) -> GitInfo {
        GitInfo {
            root: "/r".into(),
            branch: Some(branch.into()),
            head: "abc".into(),
            upstream: None,
            ahead: 0,
            behind: 0,
            changed: 0,
            linked: false,
        }
    }

    fn switch(client: ClientId, branch: &str) -> Job {
        Job::Switch {
            client,
            branch: branch.into(),
        }
    }

    #[test]
    fn statuses_and_listings_coalesce_changes_keep_order() {
        let mut q = Queue::default();
        q.push_status();
        q.push_branches(1);
        q.push_change(switch(1, "a"));
        q.push_status();
        q.push_branches(2);
        q.push_change(switch(2, "b"));
        assert_eq!(q.pending.len(), 4);
        assert_eq!(q.pop(), Some(Job::Status));
        assert_eq!(
            q.pop(),
            Some(Job::Branches {
                clients: BTreeSet::from([1, 2])
            })
        );
        assert_eq!(q.pop(), Some(switch(1, "a")));
        assert_eq!(q.pop(), Some(switch(2, "b")));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn one_job_at_a_time() {
        let mut q = Queue::default();
        q.push_status();
        q.push_status_first();
        assert_eq!(q.pending.len(), 1);
        q.start(7);
        assert_eq!(q.running, Some(7));
        assert_eq!(q.pop(), None);
        assert!(!q.finish(8));
        assert_eq!(q.running, Some(7));
        assert!(q.finish(7));
        assert_eq!(q.pop(), Some(Job::Status));
    }

    #[test]
    fn the_status_after_a_change_goes_first() {
        let mut q = Queue::default();
        q.push_change(switch(1, "a"));
        q.push_status();
        q.push_status_first();
        assert_eq!(q.pop(), Some(Job::Status));
        assert_eq!(q.pop(), Some(switch(1, "a")));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn a_client_that_left_is_dropped_from_listings_only() {
        let mut q = Queue::default();
        q.push_branches(1);
        q.push_branches(2);
        q.push_change(switch(1, "a"));
        q.drop_client(1);
        assert_eq!(
            q.pop(),
            Some(Job::Branches {
                clients: BTreeSet::from([2])
            })
        );
        assert_eq!(q.pop(), Some(switch(1, "a")));
        q.push_branches(3);
        q.drop_client(3);
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn cache_is_fresh_for_a_second_and_invalidated() {
        let mut q = Queue::default();
        let t0 = Instant::now();
        assert_eq!(q.fresh_status(t0), None);
        q.store_status(t0, Some(info("main")));
        assert_eq!(q.fresh_status(t0 + CACHE_TTL / 2), Some(Some(info("main"))));
        assert_eq!(q.fresh_status(t0 + CACHE_TTL), None);
        assert_eq!(q.last_known(), Some(Some(info("main"))));
        q.store_status(t0, None);
        assert_eq!(q.fresh_status(t0), Some(None));
        q.invalidate();
        assert_eq!(q.last_known(), None);
    }
}
