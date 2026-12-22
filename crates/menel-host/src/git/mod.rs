//! What the host knows about git without running it: the commands to run and how to read their
//! output (ADR-0014 §2 and §3).
//!
//! Everything here is pure. The runner that starts the processes sets `LC_ALL=C`,
//! `GIT_OPTIONAL_LOCKS=0` and `GIT_TERMINAL_PROMPT=0`, which the parsers rely on.

pub(crate) mod jobs;
mod parse;
mod run;

use parse::{
    classify_failure, git_info, parse_branches, parse_status, parse_toplevel, parse_worktrees,
};

/// `--untracked-files=normal` is spelled out so a user's `status.showUntrackedFiles=no` cannot
/// hide new files from the count.
pub fn status_argv() -> Vec<String> {
    argv(&[
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=normal",
    ])
}

/// Needs git 2.31 for `--path-format`. Prints three lines: see [`parse_toplevel`].
pub fn toplevel_argv() -> Vec<String> {
    argv(&[
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-dir",
        "--git-common-dir",
    ])
}

/// Output is NUL-separated fields, one ref per line: see [`parse_branches`]. `%(worktreepath)`
/// needs git 2.23.
pub fn branches_argv() -> Vec<String> {
    argv(&[
        "for-each-ref",
        "--format=%(refname)%00%(HEAD)%00%(worktreepath)",
        "refs/heads",
        "refs/remotes",
    ])
}

pub fn worktrees_argv() -> Vec<String> {
    argv(&["worktree", "list", "--porcelain"])
}

pub fn check_ref_argv(branch: &str) -> Vec<String> {
    let mut v = argv(&["check-ref-format", "--branch"]);
    v.push(branch.to_owned());
    v
}

/// `git switch` takes no pathspec, so there is no `--` to put before the name: callers must
/// run [`check_branch_name`] first, which refuses names that start with `-`.
///
/// With `remote`, creates a local branch tracking `<remote>/<branch>`.
pub fn switch_argv(branch: &str, remote: Option<&str>) -> Vec<String> {
    match remote {
        Some(remote) => {
            let mut v = argv(&["switch", "--track"]);
            v.push(format!("{remote}/{branch}"));
            v
        }
        None => {
            let mut v = argv(&["switch"]);
            v.push(branch.to_owned());
            v
        }
    }
}

/// `path` is a separate argument and comes before the branch; both come from
/// [`worktree_path`] and a name that passed [`check_branch_name`].
pub fn worktree_add_argv(path: &str, branch: &str) -> Vec<String> {
    let mut v = argv(&["worktree", "add"]);
    v.push(path.to_owned());
    v.push(branch.to_owned());
    v
}

/// Creates `branch` at `base`. Neither `branch` nor `base` may start with `-`.
pub fn worktree_add_new_argv(path: &str, branch: &str, base: &str) -> Vec<String> {
    let mut v = argv(&["worktree", "add", "-b"]);
    v.extend([branch, path, base].map(str::to_owned));
    v
}

/// Fails with "No such file or directory" when nothing is at `path`; any other answer means
/// something is there.
pub fn path_probe_argv(path: &str) -> Vec<String> {
    let mut v = argv(&["-C"]);
    v.extend([path, "rev-parse", "--git-dir"].map(str::to_owned));
    v
}

/// Fails quietly unless `rev` names a commit. `rev` may not start with `-`.
pub fn verify_commit_argv(rev: &str) -> Vec<String> {
    let mut v = argv(&["rev-parse", "--verify", "--quiet"]);
    v.push(format!("{rev}^{{commit}}"));
    v
}

fn argv(args: &[&str]) -> Vec<String> {
    std::iter::once("git")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}

/// Cheap pre-check before a name reaches git; the runner also asks `git check-ref-format
/// --branch`. The leading `-` rule is what keeps a name from being read as an option.
pub fn check_branch_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("the branch name is empty".into());
    }
    if name.starts_with('-') {
        return Err("a branch name cannot start with `-`".into());
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a branch name cannot contain spaces or control characters".into());
    }
    Ok(())
}

/// Splits `origin/feature/x` into `("origin", "feature/x")`. Only names in `remotes` (the
/// `remote/name` list from [`parse_branches`]) count: a local `feature/x` is not remote.
/// The remote is the text up to the first `/`, so a remote whose own name has a `/` is not
/// supported.
pub fn split_remote<'a>(name: &'a str, remotes: &[String]) -> Option<(&'a str, &'a str)> {
    if !remotes.iter().any(|r| r == name) {
        return None;
    }
    name.split_once('/')
}

/// `<parent of root>/<name of root>.worktrees/<branch>`, with every `/` of the branch replaced
/// by `-`. It sits next to the repository and never inside it, so `git status` stays clean
/// (ADR-0014 §3).
///
/// Works on `/`-separated paths, which is what git prints on Linux, macOS and Windows
/// (`C:/Users/me/repo`). A trailing `/` on `root` is ignored.
pub fn worktree_path(root: &str, branch: &str) -> String {
    let root = root.trim_end_matches('/');
    let branch = branch.replace('/', "-");
    match root.rsplit_once('/') {
        Some((parent, name)) => format!("{parent}/{name}.worktrees/{branch}"),
        None => format!("{root}.worktrees/{branch}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_start_with_git() {
        for v in [
            status_argv(),
            toplevel_argv(),
            branches_argv(),
            worktrees_argv(),
            check_ref_argv("x"),
            switch_argv("x", None),
            worktree_add_argv("/p", "x"),
            worktree_add_new_argv("/p", "x", "main"),
            verify_commit_argv("main"),
            path_probe_argv("/p"),
        ] {
            assert_eq!(v[0], "git");
        }
        assert_eq!(
            status_argv(),
            [
                "git",
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=normal"
            ]
        );
        assert_eq!(toplevel_argv().len(), 6);
        assert_eq!(
            branches_argv()[2],
            "--format=%(refname)%00%(HEAD)%00%(worktreepath)"
        );
        assert_eq!(worktrees_argv(), ["git", "worktree", "list", "--porcelain"]);
        assert_eq!(
            check_ref_argv("a/b"),
            ["git", "check-ref-format", "--branch", "a/b"]
        );
    }

    #[test]
    fn switch_local_and_remote() {
        assert_eq!(switch_argv("dev", None), ["git", "switch", "dev"]);
        assert_eq!(
            switch_argv("feat/x", Some("origin")),
            ["git", "switch", "--track", "origin/feat/x"]
        );
    }

    #[test]
    fn worktree_add_keeps_path_and_branch_separate() {
        assert_eq!(
            worktree_add_argv("/r.worktrees/a-b", "a/b"),
            ["git", "worktree", "add", "/r.worktrees/a-b", "a/b"]
        );
    }

    #[test]
    fn worktree_add_new_keeps_every_argument_separate() {
        assert_eq!(
            worktree_add_new_argv("/r.worktrees/a-b", "a/b", "origin/main"),
            [
                "git",
                "worktree",
                "add",
                "-b",
                "a/b",
                "/r.worktrees/a-b",
                "origin/main"
            ]
        );
        assert_eq!(
            verify_commit_argv("v1"),
            ["git", "rev-parse", "--verify", "--quiet", "v1^{commit}"]
        );
    }

    #[test]
    fn branch_name_checks() {
        assert!(check_branch_name("main").is_ok());
        assert!(check_branch_name("feature/x-1").is_ok());
        assert!(check_branch_name("").is_err());
        assert!(check_branch_name("-f").is_err());
        assert!(check_branch_name("--detach").is_err());
        assert!(check_branch_name("a b").is_err());
        assert!(check_branch_name("a\tb").is_err());
        assert!(check_branch_name("a\nb").is_err());
        assert!(check_branch_name("a\0b").is_err());
    }

    #[test]
    fn split_remote_needs_the_remote_list() {
        let remotes = vec!["origin/main".to_owned(), "origin/feature/x".to_owned()];
        assert_eq!(
            split_remote("origin/feature/x", &remotes),
            Some(("origin", "feature/x"))
        );
        assert_eq!(
            split_remote("origin/main", &remotes),
            Some(("origin", "main"))
        );
        assert_eq!(split_remote("feature/x", &remotes), None);
        assert_eq!(split_remote("origin/nope", &remotes), None);
        assert_eq!(split_remote("", &remotes), None);
        assert_eq!(split_remote("origin/main", &[]), None);
    }

    #[test]
    fn worktree_path_forms() {
        assert_eq!(
            worktree_path("/home/me/menel", "feature/git"),
            "/home/me/menel.worktrees/feature-git"
        );
        assert_eq!(
            worktree_path("C:/Users/me/menel", "fix/a/b"),
            "C:/Users/me/menel.worktrees/fix-a-b"
        );
        assert_eq!(
            worktree_path("/home/me/menel/", "dev"),
            "/home/me/menel.worktrees/dev"
        );
        assert_eq!(worktree_path("/menel", "dev"), "/menel.worktrees/dev");
        assert_eq!(worktree_path("menel", "dev"), "menel.worktrees/dev");
        assert_eq!(worktree_path("", "dev"), ".worktrees/dev");
    }
}
