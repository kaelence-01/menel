//! Bounded one-shot process runs: a timeout and an output cap, no shell.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::platform::hide_console_window;

/// Polling period while waiting for the child to exit.
const POLL: Duration = Duration::from_millis(10);
/// After a kill, how long the readers get to see their pipes close. A grandchild that inherited
/// a pipe can keep it open; the run then returns what was read so far.
const READER_GRACE: Duration = Duration::from_millis(500);

/// What [`run_limited`] captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    /// Exit code; `None` when the process was killed (timeout) or ended by a signal.
    pub code: Option<i32>,
    /// Standard output, cut to the cap.
    pub stdout: Vec<u8>,
    /// Standard error, cut to the cap.
    pub stderr: Vec<u8>,
    /// The timeout expired and the process was killed.
    pub timed_out: bool,
}

/// A `Command` for `program` prepared for background git calls.
///
/// - `GIT_OPTIONAL_LOCKS=0`: `git status` does not refresh the index, so a background poll never
///   takes the lock an agent's own `git` needs.
/// - `GIT_TERMINAL_PROMPT=0`: a missing credential fails at once instead of waiting for input
///   nobody can type.
/// - `LC_ALL=C`: stable, untranslated messages for the code that parses them.
pub fn git_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    cmd
}

/// Runs `cmd` with stdin closed and both output streams captured.
///
/// Each stream keeps at most `max_output` bytes; the rest is read and discarded so the child
/// never blocks on a full pipe. When `timeout` expires the child is killed and reaped and the
/// result has `timed_out` set. Only the direct child is killed. A spawn failure is the `Err`.
pub fn run_limited(
    cmd: &mut Command,
    timeout: Duration,
    max_output: usize,
) -> io::Result<ExecOutput> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console_window(cmd);
    let mut child = cmd.spawn()?;
    let out = Reader::start(child.stdout.take(), max_output);
    let err = Reader::start(child.stderr.take(), max_output);

    let deadline = Instant::now() + timeout;
    let (code, timed_out) = loop {
        match child.try_wait()? {
            Some(status) => break (status.code(), false),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break (None, true);
            }
            None => thread::sleep(POLL),
        }
    };
    let grace = Instant::now() + READER_GRACE;
    Ok(ExecOutput {
        code,
        stdout: out.finish(if timed_out { Some(grace) } else { None }),
        stderr: err.finish(if timed_out { Some(grace) } else { None }),
        timed_out,
    })
}

/// A thread draining one pipe into a capped buffer.
struct Reader {
    buf: Arc<Mutex<Vec<u8>>>,
    handle: Option<JoinHandle<()>>,
}

impl Reader {
    fn start<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&buf);
        let handle = pipe.map(|mut pipe| {
            thread::spawn(move || {
                let mut chunk = [0u8; 8192];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut b = shared.lock().unwrap();
                            let room = cap.saturating_sub(b.len());
                            b.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
                }
            })
        });
        Self { buf, handle }
    }

    /// Waits for the pipe to close (until `until`, when given) and takes what was read.
    fn finish(self, until: Option<Instant>) -> Vec<u8> {
        if let Some(h) = self.handle {
            match until {
                None => {
                    let _ = h.join();
                }
                Some(until) => {
                    while !h.is_finished() && Instant::now() < until {
                        thread::sleep(Duration::from_millis(5));
                    }
                    if h.is_finished() {
                        let _ = h.join();
                    }
                }
            }
        }
        std::mem::take(&mut *self.buf.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", script]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            c
        }
    }

    #[test]
    fn captures_exit_code_and_both_streams() {
        let script = if cfg!(windows) {
            "echo out& echo err 1>&2& exit 3"
        } else {
            "echo out; echo err >&2; exit 3"
        };
        let r = run_limited(&mut shell(script), Duration::from_secs(10), 1024).unwrap();
        assert_eq!(r.code, Some(3));
        assert!(!r.timed_out);
        assert!(String::from_utf8_lossy(&r.stdout).contains("out"));
        assert!(String::from_utf8_lossy(&r.stderr).contains("err"));
    }

    #[cfg(unix)]
    #[test]
    fn output_is_capped_and_the_child_does_not_block() {
        let mut c = shell("head -c 1048576 /dev/zero");
        let r = run_limited(&mut c, Duration::from_secs(10), 1024).unwrap();
        assert_eq!(r.stdout.len(), 1024);
        assert_eq!(r.code, Some(0));
        assert!(!r.timed_out);
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_the_child() {
        let mut c = Command::new("sleep");
        c.arg("30");
        let t = Instant::now();
        let r = run_limited(&mut c, Duration::from_millis(200), 1024).unwrap();
        assert!(r.timed_out);
        assert_eq!(r.code, None);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn missing_program_is_an_error() {
        let mut c = Command::new("menel-no-such-program-xyz");
        assert!(run_limited(&mut c, Duration::from_secs(1), 16).is_err());
    }

    #[test]
    fn git_command_sets_only_the_three_variables() {
        let c = git_command("git");
        let envs: Vec<_> = c
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.is_some()))
            .collect();
        assert_eq!(envs.len(), 3);
        for k in ["GIT_OPTIONAL_LOCKS", "GIT_TERMINAL_PROMPT", "LC_ALL"] {
            assert!(envs.contains(&(k.to_string(), true)), "{k}");
        }
    }
}
