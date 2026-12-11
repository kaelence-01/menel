//! The Git operations of ADR-0014 §3, written against an exec closure so they run on recorded
//! outputs in tests and on a session's real environment in the host.
//!
//! The closure runs `argv` (always starting with `git`) in the session's folder with the given
//! timeout; see [`crate::backend::SessionHandle::exec`].

use std::io;
use std::time::Duration;

use menel_ipc::msg::git::{GitBranch, GitError, GitErrorKind, GitInfo, GitWorktree};
use menel_proc::ExecOutput;

use super::{
    branches_argv, check_branch_name, check_ref_argv, classify_failure, git_info, parse_branches,
    parse_status, parse_toplevel, parse_worktrees, split_remote, status_argv, switch_argv,
    toplevel_argv, worktree_add_argv, worktree_path, worktrees_argv,
};

pub type Exec<'a> = &'a dyn Fn(Vec<String>, Duration) -> io::Result<ExecOutput>;

/// Status, listings and the branch-name check.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
/// `switch` and `worktree add` rewrite files, so they get longer.
pub const CHANGE_TIMEOUT: Duration = Duration::from_secs(30);
/// Cap per output stream, in bytes.
pub const MAX_OUTPUT: usize = 1024 * 1024;

fn fail(kind: GitErrorKind, message: impl Into<String>) -> GitError {
    GitError {
        kind,
        message: message.into(),
    }
}

/// Runs `argv`; a timeout, a kill or a spawn error is already a [`GitError`].
fn run(exec: Exec, argv: Vec<String>, timeout: Duration) -> Result<ExecOutput, GitError> {
    match exec(argv, timeout) {
        Ok(out) if out.timed_out => Err(fail(GitErrorKind::Timeout, "git took too long")),
        Ok(out) => Ok(out),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            Err(fail(GitErrorKind::Timeout, "git took too long"))
        }
        Err(e) => Err(fail(GitErrorKind::Failed, e.to_string())),
    }
}

fn succeeded(out: &ExecOutput) -> bool {
    out.code == Some(0)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn stderr_of(out: &ExecOutput) -> String {
    let s = text(&out.stderr);
    let s = s.trim();
    if s.is_empty() {
        "git failed without a message".into()
    } else {
        s.to_owned()
    }
}

/// `Ok(None)` when the folder is not in a repository. The caller tells a timeout from "no
/// repository" by the `Err`, so a slow repository can keep its last answer.
pub fn status(exec: Exec) -> Result<Option<GitInfo>, GitError> {
    let top = run(exec, toplevel_argv(), STATUS_TIMEOUT)?;
    if !succeeded(&top) {
        return match top.code {
            Some(_) => Ok(None),
            None => Err(fail(GitErrorKind::Failed, stderr_of(&top))),
        };
    }
    let Some(top) = parse_toplevel(&text(&top.stdout)) else {
        return Ok(None);
    };
    let out = run(exec, status_argv(), STATUS_TIMEOUT)?;
    if !succeeded(&out) {
        return Err(fail(GitErrorKind::Failed, stderr_of(&out)));
    }
    Ok(Some(git_info(top, parse_status(&text(&out.stdout)))))
}

/// Local branches, remote ones as `remote/name`, and the worktrees. A listing that fails comes
/// back empty.
pub fn branches(exec: Exec) -> (Vec<GitBranch>, Vec<String>, Vec<GitWorktree>) {
    let (local, remote) = match run(exec, branches_argv(), STATUS_TIMEOUT) {
        Ok(out) if succeeded(&out) => parse_branches(&text(&out.stdout)),
        _ => (Vec::new(), Vec::new()),
    };
    (local, remote, worktrees(exec))
}

fn worktrees(exec: Exec) -> Vec<GitWorktree> {
    match run(exec, worktrees_argv(), STATUS_TIMEOUT) {
        Ok(out) if succeeded(&out) => parse_worktrees(&text(&out.stdout)),
        _ => Vec::new(),
    }
}

fn check_name(exec: Exec, branch: &str) -> Result<(), GitError> {
    check_branch_name(branch).map_err(|m| fail(GitErrorKind::Failed, m))?;
    let out = run(exec, check_ref_argv(branch), STATUS_TIMEOUT)?;
    if succeeded(&out) {
        Ok(())
    } else {
        Err(fail(GitErrorKind::NotFound, stderr_of(&out)))
    }
}

fn classify(stderr: String, changed: u32) -> GitError {
    let kind = match classify_failure(&stderr) {
        GitErrorKind::Uncommitted { .. } => GitErrorKind::Uncommitted {
            changed: changed.max(1),
        },
        other => other,
    };
    fail(kind, stderr)
}

fn not_a_repository() -> GitError {
    fail(
        GitErrorKind::NotFound,
        "this folder is not in a git repository",
    )
}

/// Switches the session's working tree to `branch` (local, or `remote/name`), never over
/// uncommitted changes. `Ok` carries a message for the UI.
pub fn switch(exec: Exec, branch: &str) -> Result<String, GitError> {
    check_name(exec, branch)?;
    let info = status(exec)?.ok_or_else(not_a_repository)?;
    if info.changed > 0 {
        let n = info.changed;
        return Err(fail(
            GitErrorKind::Uncommitted { changed: n },
            format!(
                "{n} uncommitted change{} in {}",
                if n == 1 { "" } else { "s" },
                info.root
            ),
        ));
    }
    let (local, remote, _) = branches(exec);
    let mut target = branch;
    let argv = match local.iter().find(|b| b.name == branch) {
        Some(b) => {
            if let (false, Some(path)) = (b.current, &b.worktree) {
                return Err(fail(
                    GitErrorKind::CheckedOutElsewhere { path: path.clone() },
                    format!("`{branch}` is checked out at {path}"),
                ));
            }
            switch_argv(branch, None)
        }
        None => match split_remote(branch, &remote) {
            Some((name, local_name)) => {
                target = local_name;
                switch_argv(local_name, Some(name))
            }
            None => switch_argv(branch, None),
        },
    };
    let out = run(exec, argv, CHANGE_TIMEOUT)?;
    if succeeded(&out) {
        Ok(format!("Switched to {target}"))
    } else {
        Err(classify(stderr_of(&out), info.changed))
    }
}

/// Finds or creates the worktree of `branch`; `Ok` is its path. A remote branch gets a local
/// one of the same name, which git creates and sets to track the remote.
pub fn worktree(exec: Exec, branch: &str) -> Result<String, GitError> {
    check_name(exec, branch)?;
    let info = status(exec)?.ok_or_else(not_a_repository)?;
    let (_, remote, trees) = branches(exec);
    let local = split_remote(branch, &remote).map_or(branch, |(_, name)| name);
    if let Some(wt) = trees.iter().find(|w| w.branch.as_deref() == Some(local)) {
        return Ok(wt.path.clone());
    }
    // From the main worktree, so a session inside a linked one does not nest the new folder
    // under that one's name.
    let root = trees
        .iter()
        .find(|w| w.main)
        .map_or(info.root.as_str(), |w| w.path.as_str());
    let path = worktree_path(root, local);
    let out = run(exec, worktree_add_argv(&path, local), CHANGE_TIMEOUT)?;
    if succeeded(&out) {
        Ok(path)
    } else {
        Err(classify(stderr_of(&out), 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const ROOT: &str = "/w/repo";

    fn ok(stdout: &str) -> ExecOutput {
        ExecOutput {
            code: Some(0),
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
            timed_out: false,
        }
    }

    fn failed(stderr: &str) -> ExecOutput {
        ExecOutput {
            code: Some(128),
            stdout: vec![],
            stderr: stderr.as_bytes().to_vec(),
            timed_out: false,
        }
    }

    fn timed_out() -> ExecOutput {
        ExecOutput {
            code: None,
            stdout: vec![],
            stderr: vec![],
            timed_out: true,
        }
    }

    /// Recorded output per command, picked by git's subcommand; logs what ran.
    struct Fake {
        status: String,
        branches: String,
        worktrees: String,
        switch: Option<ExecOutput>,
        add: Option<ExecOutput>,
        ref_ok: bool,
        toplevel_ok: bool,
        ran: RefCell<Vec<Vec<String>>>,
    }

    impl Fake {
        fn clean() -> Self {
            Fake {
                status: "# branch.oid 8e077649c54710003f767ddbf90708491dcf2079\0# branch.head main\0"
                    .into(),
                branches: "refs/heads/main\0*\0/w/repo\nrefs/heads/dev\0 \0\n\
                           refs/heads/busy\0 \0/w/repo.worktrees/busy\n\
                           refs/remotes/origin/HEAD\0 \0\nrefs/remotes/origin/main\0 \0\n\
                           refs/remotes/origin/feat/x\0 \0\n"
                    .into(),
                worktrees: "worktree /w/repo\nHEAD 8e077649c54710003f767ddbf90708491dcf2079\nbranch refs/heads/main\n\n\
                            worktree /w/repo.worktrees/busy\nHEAD 8e077649c54710003f767ddbf90708491dcf2079\nbranch refs/heads/busy\n\n"
                    .into(),
                switch: None,
                add: None,
                ref_ok: true,
                toplevel_ok: true,
                ran: RefCell::new(Vec::new()),
            }
        }

        fn dirty(mut self, n: usize) -> Self {
            for i in 0..n {
                self.status.push_str(&format!("? f{i}\0"));
            }
            self
        }

        fn call(&self, argv: Vec<String>, _t: Duration) -> io::Result<ExecOutput> {
            self.ran.borrow_mut().push(argv.clone());
            Ok(match argv[1].as_str() {
                "rev-parse" if self.toplevel_ok => {
                    ok(&format!("{ROOT}\n{ROOT}/.git\n{ROOT}/.git\n"))
                }
                "rev-parse" => failed("fatal: not a git repository"),
                "status" => ok(&self.status),
                "for-each-ref" => ok(&self.branches),
                "worktree" if argv[2] == "list" => ok(&self.worktrees),
                "worktree" => self.add.clone().unwrap_or_else(|| ok("")),
                "check-ref-format" if self.ref_ok => ok(""),
                "check-ref-format" => failed("fatal: 'a..b' is not a valid branch name"),
                "switch" => self.switch.clone().unwrap_or_else(|| ok("")),
                other => panic!("unexpected git {other}"),
            })
        }

        fn ran_any(&self, sub: &str) -> bool {
            self.ran.borrow().iter().any(|a| a[1] == sub)
        }
    }

    fn with<T>(f: &Fake, run: impl FnOnce(Exec) -> T) -> T {
        run(&|argv, t| f.call(argv, t))
    }

    #[test]
    fn status_in_a_repository_and_outside_one() {
        let f = Fake::clean().dirty(2);
        let info = with(&f, status).unwrap().unwrap();
        assert_eq!((info.root.as_str(), info.changed), (ROOT, 2));
        assert_eq!(info.branch.as_deref(), Some("main"));
        let mut f = Fake::clean();
        f.toplevel_ok = false;
        assert_eq!(with(&f, status).unwrap(), None);
        assert!(!f.ran_any("status"), "no status outside a repository");
    }

    #[test]
    fn status_timeout_and_spawn_error_are_errors_not_none() {
        let e = status(&|_, _| Ok(timed_out())).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Timeout);
        let e = status(&|_, _| Err(io::Error::new(io::ErrorKind::NotFound, "no git"))).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Failed);
        assert!(e.message.contains("no git"));
        let e = status(&|_, _| Err(io::Error::new(io::ErrorKind::TimedOut, "late"))).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Timeout);
    }

    #[test]
    fn branches_lists_local_remote_and_worktrees() {
        let f = Fake::clean();
        let (local, remote, trees) = with(&f, branches);
        assert_eq!(local.len(), 3);
        assert_eq!(remote, ["origin/main", "origin/feat/x"]);
        assert_eq!(trees.len(), 2);
        assert!(trees[0].main);
    }

    #[test]
    fn switch_refuses_bad_names_without_running_switch() {
        let f = Fake::clean();
        let e = with(&f, |x| switch(x, "-f")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Failed);
        assert!(f.ran.borrow().is_empty());
        let mut f = Fake::clean();
        f.ref_ok = false;
        let e = with(&f, |x| switch(x, "a..b")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::NotFound);
        assert!(e.message.contains("not a valid branch name"));
        assert!(!f.ran_any("switch"));
    }

    #[test]
    fn switch_over_uncommitted_changes_is_refused() {
        let f = Fake::clean().dirty(3);
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Uncommitted { changed: 3 });
        assert_eq!(e.message, "3 uncommitted changes in /w/repo");
        assert!(!f.ran_any("switch"));
        let f = Fake::clean().dirty(1);
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.message, "1 uncommitted change in /w/repo");
    }

    #[test]
    fn switch_to_a_branch_checked_out_elsewhere() {
        let f = Fake::clean();
        let e = with(&f, |x| switch(x, "busy")).unwrap_err();
        assert_eq!(
            e.kind,
            GitErrorKind::CheckedOutElsewhere {
                path: "/w/repo.worktrees/busy".into()
            }
        );
        assert!(!f.ran_any("switch"));
    }

    #[test]
    fn switch_local_and_remote() {
        let f = Fake::clean();
        assert_eq!(with(&f, |x| switch(x, "dev")).unwrap(), "Switched to dev");
        assert_eq!(f.ran.borrow().last().unwrap(), &["git", "switch", "dev"]);
        let f = Fake::clean();
        assert_eq!(
            with(&f, |x| switch(x, "origin/feat/x")).unwrap(),
            "Switched to feat/x"
        );
        assert_eq!(
            f.ran.borrow().last().unwrap(),
            &["git", "switch", "--track", "origin/feat/x"]
        );
    }

    #[test]
    fn switch_not_in_a_repository() {
        let mut f = Fake::clean();
        f.toplevel_ok = false;
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::NotFound);
    }

    #[test]
    fn switch_failure_is_classified_with_gits_message() {
        let mut f = Fake::clean();
        f.switch = Some(failed("fatal: invalid reference: nope"));
        let e = with(&f, |x| switch(x, "nope")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::NotFound);
        assert_eq!(e.message, "fatal: invalid reference: nope");

        let mut f = Fake::clean();
        f.switch = Some(failed(
            "error: Your local changes to the following files would be overwritten by checkout:\n\ta\nPlease commit your changes or stash them before you switch branches.",
        ));
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Uncommitted { changed: 1 });

        let mut f = Fake::clean();
        f.switch = Some(failed("fatal: something else"));
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Failed);

        let mut f = Fake::clean();
        f.switch = Some(timed_out());
        let e = with(&f, |x| switch(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Timeout);
    }

    #[test]
    fn worktree_existing_returns_its_path_without_creating() {
        let f = Fake::clean();
        assert_eq!(
            with(&f, |x| worktree(x, "busy")).unwrap(),
            "/w/repo.worktrees/busy"
        );
        assert!(
            !f.ran
                .borrow()
                .iter()
                .any(|a| a[1] == "worktree" && a[2] == "add")
        );
    }

    #[test]
    fn worktree_new_local_and_remote() {
        let f = Fake::clean();
        assert_eq!(
            with(&f, |x| worktree(x, "dev")).unwrap(),
            "/w/repo.worktrees/dev"
        );
        assert_eq!(
            f.ran.borrow().last().unwrap(),
            &["git", "worktree", "add", "/w/repo.worktrees/dev", "dev"]
        );
        let f = Fake::clean();
        assert_eq!(
            with(&f, |x| worktree(x, "origin/feat/x")).unwrap(),
            "/w/repo.worktrees/feat-x"
        );
        assert_eq!(
            f.ran.borrow().last().unwrap(),
            &[
                "git",
                "worktree",
                "add",
                "/w/repo.worktrees/feat-x",
                "feat/x"
            ]
        );
    }

    #[test]
    fn worktree_failure_and_timeout() {
        let mut f = Fake::clean();
        f.add = Some(failed("fatal: invalid reference: nope"));
        let e = with(&f, |x| worktree(x, "nope")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::NotFound);
        let mut f = Fake::clean();
        f.add = Some(failed("fatal: '/w/repo.worktrees/dev' already exists"));
        let e = with(&f, |x| worktree(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Failed);
        let mut f = Fake::clean();
        f.add = Some(timed_out());
        let e = with(&f, |x| worktree(x, "dev")).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Timeout);
    }

    #[test]
    fn worktree_from_a_linked_worktree_uses_the_main_one() {
        let mut f = Fake::clean();
        f.worktrees = "worktree /w/repo\nHEAD 8e077649c54710003f767ddbf90708491dcf2079\nbranch refs/heads/main\n\n\
                       worktree /w/repo.worktrees/busy\nHEAD 8e077649c54710003f767ddbf90708491dcf2079\nbranch refs/heads/busy\n\n"
            .into();
        // The session's own root is the linked one.
        let exec = |argv: Vec<String>, t: Duration| {
            if argv[1] == "rev-parse" {
                Ok(ok(
                    "/w/repo.worktrees/busy\n/w/repo/.git/worktrees/busy\n/w/repo/.git\n",
                ))
            } else {
                f.call(argv, t)
            }
        };
        assert_eq!(worktree(&exec, "dev").unwrap(), "/w/repo.worktrees/dev");
    }
}
