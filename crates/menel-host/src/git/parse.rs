//! Readers for the output of the commands in the parent module. None of them panics: input
//! they do not understand is skipped, so a newer git that adds lines or fields keeps working.

use menel_ipc::msg::git::{GitBranch, GitErrorKind, GitInfo, GitWorktree};

const SHORT_HASH: usize = 8;

fn short(oid: &str) -> String {
    oid.chars().take(SHORT_HASH).collect()
}

/// The three paths printed by [`super::toplevel_argv`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toplevel {
    pub root: String,
    pub git_dir: String,
    pub common_dir: String,
}

impl Toplevel {
    /// A linked worktree has its own git dir, apart from the one it shares.
    pub fn linked(&self) -> bool {
        self.git_dir != self.common_dir
    }
}

/// `None` when fewer than three lines came back (not in a repository, or a bare one).
pub fn parse_toplevel(stdout: &str) -> Option<Toplevel> {
    let mut lines = stdout.lines().map(|l| l.trim_end_matches('\r'));
    let root = lines.next().filter(|l| !l.is_empty())?;
    let git_dir = lines.next().filter(|l| !l.is_empty())?;
    let common_dir = lines.next().filter(|l| !l.is_empty())?;
    Some(Toplevel {
        root: root.to_owned(),
        git_dir: git_dir.to_owned(),
        common_dir: common_dir.to_owned(),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusSummary {
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// First 8 characters of the commit id; empty before the first commit.
    pub head: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed, staged, conflicted and untracked entries. Ignored files are not counted.
    pub changed: u32,
}

/// Reads `git status --porcelain=v2 --branch -z`: NUL-separated records, headers first.
pub fn parse_status(stdout: &str) -> StatusSummary {
    let mut s = StatusSummary::default();
    let mut records = stdout.split('\0');
    while let Some(rec) = records.next() {
        if let Some(h) = rec.strip_prefix("# ") {
            header(&mut s, h);
        } else if rec.starts_with("2 ") {
            // A rename or copy is followed by its original path as a record of its own.
            records.next();
            s.changed += 1;
        } else if rec.starts_with("1 ") || rec.starts_with("u ") || rec.starts_with("? ") {
            s.changed += 1;
        }
    }
    s
}

fn header(s: &mut StatusSummary, h: &str) {
    if let Some(oid) = h.strip_prefix("branch.oid ") {
        s.head = if oid == "(initial)" {
            String::new()
        } else {
            short(oid)
        };
    } else if let Some(name) = h.strip_prefix("branch.head ") {
        s.branch = (name != "(detached)").then(|| name.to_owned());
    } else if let Some(up) = h.strip_prefix("branch.upstream ") {
        s.upstream = Some(up.to_owned());
    } else if let Some(ab) = h.strip_prefix("branch.ab ") {
        let mut it = ab.split(' ');
        let ahead = it.next().and_then(|a| a.strip_prefix('+'));
        let behind = it.next().and_then(|b| b.strip_prefix('-'));
        if let (Some(a), Some(b)) = (ahead, behind) {
            s.ahead = a.parse().unwrap_or(0);
            s.behind = b.parse().unwrap_or(0);
        }
    }
}

pub fn git_info(top: Toplevel, status: StatusSummary) -> GitInfo {
    GitInfo {
        linked: top.linked(),
        root: top.root,
        branch: status.branch,
        head: status.head,
        upstream: status.upstream,
        ahead: status.ahead,
        behind: status.behind,
        changed: status.changed,
    }
}

/// Reads [`super::branches_argv`]: local branches, and remote ones as `remote/name` without the
/// `remote/HEAD` pointers.
pub fn parse_branches(stdout: &str) -> (Vec<GitBranch>, Vec<String>) {
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for line in stdout.lines() {
        let mut f = line.split('\0');
        let Some(refname) = f.next() else { continue };
        let is_head = f.next() == Some("*");
        let worktree = f.next().filter(|p| !p.is_empty());
        if let Some(name) = refname.strip_prefix("refs/heads/") {
            local.push(GitBranch {
                name: name.to_owned(),
                current: is_head,
                worktree: worktree.map(str::to_owned),
            });
        } else if let Some(name) = refname.strip_prefix("refs/remotes/")
            && name.rsplit('/').next() != Some("HEAD")
        {
            remote.push(name.to_owned());
        }
    }
    (local, remote)
}

/// Reads `git worktree list --porcelain`. The first block is the main worktree. Bare entries
/// and prunable ones (whose folder is gone) are left out: neither can host a tab.
pub fn parse_worktrees(stdout: &str) -> Vec<GitWorktree> {
    let mut out = Vec::new();
    let mut block = Block::default();
    let mut first = true;
    for line in stdout.lines().map(|l| l.trim_end_matches('\r')) {
        if line.is_empty() {
            block.finish(&mut out, first);
            first = false;
            block = Block::default();
        } else {
            block.line(line);
        }
    }
    block.finish(&mut out, first);
    out
}

#[derive(Default)]
struct Block {
    path: Option<String>,
    head: String,
    branch: Option<String>,
    skip: bool,
    seen: bool,
}

impl Block {
    fn line(&mut self, line: &str) {
        self.seen = true;
        if let Some(p) = line.strip_prefix("worktree ") {
            self.path = Some(p.to_owned());
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            self.head = short(h);
        } else if let Some(b) = line.strip_prefix("branch ") {
            self.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_owned());
        } else if line == "bare" || line == "prunable" || line.starts_with("prunable ") {
            self.skip = true;
        }
    }

    fn finish(self, out: &mut Vec<GitWorktree>, first: bool) {
        if !self.seen || self.skip {
            return;
        }
        if let Some(path) = self.path {
            out.push(GitWorktree {
                path,
                branch: self.branch,
                head: self.head,
                main: first,
            });
        }
    }
}

/// Maps the stderr of a failed `git switch` or `git worktree add` (English, `LC_ALL=C`) to what
/// the UI can act on. `Uncommitted` carries `changed: 0`: git does not say how many files, so
/// the caller fills it from its own status. `BranchExists` and `PathExists` may only be sent in
/// answer to `GitWorktreeAdd`: other callers must replace them.
pub fn classify_failure(stderr: &str) -> GitErrorKind {
    for line in stderr.lines() {
        for marker in [
            "is already checked out at '",
            "is already used by worktree at '",
        ] {
            if let Some((_, rest)) = line.split_once(marker) {
                let path = rest.rsplit_once('\'').map_or(rest, |(p, _)| p);
                return GitErrorKind::CheckedOutElsewhere {
                    path: path.to_owned(),
                };
            }
        }
    }
    for line in stderr.lines() {
        if line.starts_with("fatal: a branch named '") && line.ends_with("' already exists") {
            return GitErrorKind::BranchExists;
        }
        if let Some(path) = line
            .strip_prefix("fatal: '")
            .and_then(|l| l.strip_suffix("' already exists"))
        {
            return GitErrorKind::PathExists {
                path: path.to_owned(),
            };
        }
    }
    let has = |s: &str| stderr.contains(s);
    if has("invalid reference") || has("did not match any") || has("not a valid branch name") {
        GitErrorKind::NotFound
    } else if has("would be overwritten by checkout")
        || has("Please commit your changes or stash them")
    {
        GitErrorKind::Uncommitted { changed: 0 }
    } else {
        GitErrorKind::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/tmp/fx/work";

    #[test]
    fn toplevel_main_and_linked() {
        let main = parse_toplevel(&format!("{ROOT}\n{ROOT}/.git\n{ROOT}/.git\n")).unwrap();
        assert_eq!(main.root, ROOT);
        assert!(!main.linked());
        let linked = parse_toplevel(
            "/tmp/fx/work.worktrees/feat-x\n/tmp/fx/work/.git/worktrees/feat-x\n/tmp/fx/work/.git\n",
        )
        .unwrap();
        assert_eq!(linked.root, "/tmp/fx/work.worktrees/feat-x");
        assert!(linked.linked());
    }

    #[test]
    fn toplevel_rejects_short_output() {
        assert_eq!(parse_toplevel(""), None);
        assert_eq!(parse_toplevel("/a\n/a/.git\n"), None);
        assert_eq!(parse_toplevel("/a\n\n/a/.git\n"), None);
        let crlf = parse_toplevel("C:/r\r\nC:/r/.git\r\nC:/r/.git\r\n").unwrap();
        assert_eq!(crlf.root, "C:/r");
    }

    #[test]
    fn status_clean_branch_with_upstream() {
        let out = "# branch.oid 8e077649c54710003f767ddbf90708491dcf2079\0# branch.head main\0\
                   # branch.upstream origin/main\0# branch.ab +0 -0\0";
        assert_eq!(
            parse_status(out),
            StatusSummary {
                branch: Some("main".into()),
                head: "8e077649".into(),
                upstream: Some("origin/main".into()),
                ahead: 0,
                behind: 0,
                changed: 0,
            }
        );
    }

    #[test]
    fn status_counts_changed_staged_untracked_and_rename_once() {
        let out = "# branch.oid 8e077649c54710003f767ddbf90708491dcf2079\0# branch.head main\0\
            # branch.upstream origin/main\0# branch.ab +0 -0\0\
            1 .M N... 100644 100644 100644 78981922613b2afb6025042ff6bd878ac1994e85 78981922613b2afb6025042ff6bd878ac1994e85 a\0\
            1 M. N... 100644 100644 100644 61780798228d17af2d34fce4cfbdf35556832472 975fbec8256d3e8a3797e7a3611380f27c49f4ac b\0\
            2 R. N... 100644 100644 100644 f2ad6c76f0115a6ba5b00456a849810e7ec0af20 f2ad6c76f0115a6ba5b00456a849810e7ec0af20 R100 d\0c\0\
            ? new\0";
        assert_eq!(parse_status(out).changed, 4);
    }

    #[test]
    fn status_rename_original_that_looks_like_a_record_is_not_counted() {
        let out = "2 R. N... 100644 100644 100644 aa bb R100 new\0? old\0? other\0";
        assert_eq!(parse_status(out).changed, 2);
    }

    #[test]
    fn status_conflict_and_ignored() {
        let out = "# branch.oid f78da2e9aa44a947a1142653ac91aa280d8a4b0d\0# branch.head main\0\
            # branch.upstream origin/main\0# branch.ab +3 -1\0\
            u UU N... 100644 100644 100644 100644 78981922613b2afb6025042ff6bd878ac1994e85 f719efd430d52bcfc8566a43b2eb655688d38871 5626abf0f72e58d7a153368ba57db4c673c0e171 a\0\
            ! target/\0";
        let s = parse_status(out);
        assert_eq!(s.changed, 1);
        assert_eq!((s.ahead, s.behind), (3, 1));
    }

    #[test]
    fn status_ahead_and_behind() {
        let out = "# branch.oid a24699ce296f1752580f3dba840e6ed709128f92\0# branch.head main\0\
                   # branch.upstream origin/main\0# branch.ab +2 -1\0";
        let s = parse_status(out);
        assert_eq!((s.ahead, s.behind), (2, 1));
    }

    #[test]
    fn status_detached_head() {
        let out =
            "# branch.oid a24699ce296f1752580f3dba840e6ed709128f92\0# branch.head (detached)\0";
        let s = parse_status(out);
        assert_eq!(s.branch, None);
        assert_eq!(s.head, "a24699ce");
        assert_eq!(s.upstream, None);
    }

    #[test]
    fn status_fresh_repository() {
        let s = parse_status("# branch.oid (initial)\0# branch.head main\0");
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.head, "");
    }

    #[test]
    fn status_ignores_unknown_headers_and_bad_ab() {
        let out = "# branch.future thing\0# stash 3\0# branch.ab nonsense\0# branch.ab +x -y\0\
                   # branch.head dev\0";
        let s = parse_status(out);
        assert_eq!(s.branch.as_deref(), Some("dev"));
        assert_eq!((s.ahead, s.behind), (0, 0));
    }

    #[test]
    fn garbage_never_panics() {
        let inputs = [
            "",
            "\0",
            "\0\0\0",
            "2 ",
            "2 \0",
            "# ",
            "# branch.ab ",
            "# branch.ab +",
            "# branch.oid ",
            "\u{1F600}\0\u{FFFD}",
            "# branch.oid \u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}",
            "refs/heads/\0\0",
            "\n\n\0\n",
            "worktree\nHEAD\nbranch\n\n\n",
        ];
        for i in inputs {
            let _ = parse_status(i);
            let _ = parse_toplevel(i);
            let _ = parse_branches(i);
            let _ = parse_worktrees(i);
            let _ = classify_failure(i);
        }
        assert_eq!(parse_status(""), StatusSummary::default());
        assert_eq!(parse_branches(""), (vec![], vec![]));
        assert!(parse_worktrees("").is_empty());
    }

    #[test]
    fn info_combines_both() {
        let top = Toplevel {
            root: "/r".into(),
            git_dir: "/r/.git/worktrees/w".into(),
            common_dir: "/r/.git".into(),
        };
        let st = StatusSummary {
            branch: Some("dev".into()),
            head: "abcd1234".into(),
            upstream: Some("origin/dev".into()),
            ahead: 1,
            behind: 2,
            changed: 3,
        };
        assert_eq!(
            git_info(top, st),
            GitInfo {
                root: "/r".into(),
                branch: Some("dev".into()),
                head: "abcd1234".into(),
                upstream: Some("origin/dev".into()),
                ahead: 1,
                behind: 2,
                changed: 3,
                linked: true,
            }
        );
    }

    #[test]
    fn branches_local_remote_and_worktrees() {
        let out = "refs/heads/feat/x\0 \0/tmp/fx/work.worktrees/feat-x\n\
                   refs/heads/main\0*\0/tmp/fx/work\n\
                   refs/heads/other\0 \0\n\
                   refs/remotes/origin/HEAD\0 \0\n\
                   refs/remotes/origin/main\0 \0\n\
                   refs/remotes/origin/feature/y\0 \0\n";
        let (local, remote) = parse_branches(out);
        assert_eq!(
            local,
            vec![
                GitBranch {
                    name: "feat/x".into(),
                    current: false,
                    worktree: Some("/tmp/fx/work.worktrees/feat-x".into()),
                },
                GitBranch {
                    name: "main".into(),
                    current: true,
                    worktree: Some("/tmp/fx/work".into()),
                },
                GitBranch {
                    name: "other".into(),
                    current: false,
                    worktree: None,
                },
            ]
        );
        assert_eq!(remote, ["origin/main", "origin/feature/y"]);
    }

    #[test]
    fn branches_ignore_other_refs() {
        let (local, remote) = parse_branches("refs/tags/v1\0 \0\nrefs/stash\0 \0\n");
        assert!(local.is_empty() && remote.is_empty());
    }

    #[test]
    fn worktrees_main_linked_and_detached() {
        let out = "worktree /tmp/fx/work\nHEAD a24699ce296f1752580f3dba840e6ed709128f92\nbranch refs/heads/main\n\n\
                   worktree /tmp/fx/work.worktrees/det\nHEAD a24699ce296f1752580f3dba840e6ed709128f92\ndetached\n\n\
                   worktree /tmp/fx/work.worktrees/feat-x\nHEAD 59c9b1ca1c80f548f89eca9ae463407a30282a22\nbranch refs/heads/feat/x\nlocked reason\n\n";
        assert_eq!(
            parse_worktrees(out),
            vec![
                GitWorktree {
                    path: "/tmp/fx/work".into(),
                    branch: Some("main".into()),
                    head: "a24699ce".into(),
                    main: true,
                },
                GitWorktree {
                    path: "/tmp/fx/work.worktrees/det".into(),
                    branch: None,
                    head: "a24699ce".into(),
                    main: false,
                },
                GitWorktree {
                    path: "/tmp/fx/work.worktrees/feat-x".into(),
                    branch: Some("feat/x".into()),
                    head: "59c9b1ca".into(),
                    main: false,
                },
            ]
        );
    }

    #[test]
    fn worktrees_skip_bare_and_prunable_and_unknown_lines() {
        let out = "worktree /srv/repo.git\nbare\n\n\
                   worktree /srv/a\nHEAD 1234567890\nbranch refs/heads/a\nfuture line\n\n\
                   worktree /srv/gone\nHEAD 1234567890\nbranch refs/heads/g\nprunable gitdir file points to non-existent location\n";
        let wts = parse_worktrees(out);
        assert_eq!(wts.len(), 1);
        assert_eq!(wts[0].path, "/srv/a");
        assert!(!wts[0].main);
    }

    #[test]
    fn failure_checked_out_elsewhere() {
        let sw = "fatal: 'feat/x' is already used by worktree at '/tmp/fx/work.worktrees/feat-x'\n";
        let want = GitErrorKind::CheckedOutElsewhere {
            path: "/tmp/fx/work.worktrees/feat-x".into(),
        };
        assert_eq!(classify_failure(sw), want);
        let add = "Preparing worktree (checking out 'feat/x')\n\
                   fatal: 'feat/x' is already used by worktree at '/tmp/fx/work.worktrees/feat-x'\n";
        assert_eq!(classify_failure(add), want);
        let old = "fatal: 'dev' is already checked out at 'C:/Users/me/dev tree'\n";
        assert_eq!(
            classify_failure(old),
            GitErrorKind::CheckedOutElsewhere {
                path: "C:/Users/me/dev tree".into()
            }
        );
    }

    #[test]
    fn failure_not_found() {
        assert_eq!(
            classify_failure("fatal: invalid reference: nope\n"),
            GitErrorKind::NotFound
        );
        assert_eq!(
            classify_failure("fatal: invalid reference: origin/nope\n"),
            GitErrorKind::NotFound
        );
        assert_eq!(
            classify_failure("fatal: 'a..b' is not a valid branch name\n"),
            GitErrorKind::NotFound
        );
        assert_eq!(
            classify_failure("error: pathspec 'x' did not match any file(s) known to git\n"),
            GitErrorKind::NotFound
        );
    }

    #[test]
    fn failure_uncommitted() {
        let err = "error: Your local changes to the following files would be overwritten by checkout:\n\
                   \ta\nPlease commit your changes or stash them before you switch branches.\nAborting\n";
        assert_eq!(
            classify_failure(err),
            GitErrorKind::Uncommitted { changed: 0 }
        );
    }

    #[test]
    fn failure_already_exists() {
        assert_eq!(
            classify_failure(
                "Preparing worktree (new branch 'x')\nfatal: '../work.worktrees/det' already exists\n"
            ),
            GitErrorKind::PathExists {
                path: "../work.worktrees/det".into()
            }
        );
        assert_eq!(
            classify_failure("fatal: a branch named 'dev' already exists\n"),
            GitErrorKind::BranchExists
        );
    }

    #[test]
    fn failure_other() {
        assert_eq!(classify_failure(""), GitErrorKind::Failed);
    }
}
