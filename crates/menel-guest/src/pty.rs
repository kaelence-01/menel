//! Native Linux PTY sessions.
//!
//! A session owns the PTY master, a reader thread that forwards output through a bounded channel
//! (backpressure: when the consumer is slow the reader blocks, the PTY fills up and the child
//! blocks; bytes are never dropped) and a waiter thread that reaps the child.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{Mode, OFlags, open};
use rustix::process::{Pid, Signal, ioctl_tiocsctty, kill_process_group, setsid};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::stdio::stdin;
use rustix::termios::{Winsize, tcsetwinsize};

/// Chunks buffered between the PTY reader thread and the consumer.
const CHANNEL_DEPTH: usize = 64;
/// Size of one read from the PTY master.
const READ_BUF: usize = 64 * 1024;
/// Time between SIGHUP and SIGKILL in [`PtySession::kill`].
const KILL_GRACE: Duration = Duration::from_secs(2);

/// Shared exit state set by the waiter thread.
struct ExitState {
    code: Mutex<Option<i32>>,
    changed: Condvar,
}

/// A running child attached to a PTY.
pub struct PtySession {
    master: File,
    pid: Pid,
    exit: Arc<ExitState>,
}

fn winsize(cols: u16, rows: u16) -> Winsize {
    Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

impl PtySession {
    /// Starts `argv` on a new PTY of `cols` x `rows`. Returns the session and the receiver of
    /// its output chunks; the channel closes when the PTY reaches EOF.
    pub fn spawn(argv: &[String], cols: u16, rows: u16) -> io::Result<(Self, Receiver<Vec<u8>>)> {
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;

        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
        grantpt(&master)?;
        unlockpt(&master)?;
        let name = ptsname(&master, Vec::new())?;
        let slave: OwnedFd = open(
            name.as_c_str(),
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        tcsetwinsize(&slave, winsize(cols, rows))?;

        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        if std::env::var_os("TERM").is_none() {
            cmd.env("TERM", "xterm-256color");
        }
        // SAFETY: the closure runs between fork and exec and only issues the async-signal-safe
        // syscalls setsid(2) and ioctl(TIOCSCTTY) through rustix; it allocates nothing and
        // touches no locks. By then std has already dup2'ed the slave onto fds 0-2.
        unsafe {
            cmd.pre_exec(|| {
                setsid()?;
                ioctl_tiocsctty(stdin())?;
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        // The parent must not keep slave descriptors open, or the master would never see EOF.
        drop(cmd);

        let pid = Pid::from_raw(child.id() as i32)
            .ok_or_else(|| io::Error::other("child pid out of range"))?;
        let exit = Arc::new(ExitState {
            code: Mutex::new(None),
            changed: Condvar::new(),
        });

        let waiter_exit = Arc::clone(&exit);
        thread::spawn(move || {
            let code = child.wait().map(exit_code).unwrap_or(-1);
            *waiter_exit.code.lock().unwrap() = Some(code);
            waiter_exit.changed.notify_all();
        });

        let (tx, rx) = sync_channel::<Vec<u8>>(CHANNEL_DEPTH);
        let mut reader = File::from(master.try_clone()?);
        thread::spawn(move || {
            let mut buf = vec![0u8; READ_BUF];
            loop {
                match reader.read(&mut buf) {
                    // EIO on the master after the slave side closed is a normal EOF on Linux.
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });

        Ok((
            Self {
                master: File::from(master),
                pid,
                exit,
            },
            rx,
        ))
    }

    /// Pid of the session leader (also the session and process group id).
    pub fn pid(&self) -> i32 {
        self.pid.as_raw_nonzero().get()
    }

    /// Writes bytes to the PTY master (the child's stdin).
    pub fn write_input(&self, bytes: &[u8]) -> io::Result<()> {
        (&self.master).write_all(bytes)
    }

    /// Changes the terminal size; the kernel delivers SIGWINCH to the foreground group.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        tcsetwinsize(&self.master, winsize(cols, rows))?;
        Ok(())
    }

    /// Exit code if the child has been reaped.
    pub fn try_exit(&self) -> Option<i32> {
        *self.exit.code.lock().unwrap()
    }

    /// Waits up to `timeout` for the child to exit.
    pub fn wait_exit(&self, timeout: Duration) -> Option<i32> {
        let guard = self.exit.code.lock().unwrap();
        let (guard, _) = self
            .exit
            .changed
            .wait_timeout_while(guard, timeout, |c| c.is_none())
            .unwrap();
        *guard
    }

    /// Signals the whole process group with SIGHUP, then SIGKILL after a grace period if any
    /// member is still alive. Returns immediately; the escalation runs on a helper thread.
    pub fn kill(&self) {
        if self.try_exit().is_some() {
            return;
        }
        let pid = self.pid;
        // The leader is alive (not reaped yet), so the group id is ours and cannot be reused.
        let _ = kill_process_group(pid, Signal::HUP);
        thread::spawn(move || {
            let deadline = Instant::now() + KILL_GRACE;
            while Instant::now() < deadline {
                if rustix::process::test_kill_process_group(pid).is_err() {
                    return; // group is empty
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = kill_process_group(pid, Signal::KILL);
        });
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        if self.try_exit().is_none() {
            let _ = kill_process_group(self.pid, Signal::KILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(argv: &[&str]) -> (Vec<u8>, i32) {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let (s, rx) = PtySession::spawn(&argv, 80, 24).unwrap();
        let mut out = Vec::new();
        while let Ok(chunk) = rx.recv_timeout(Duration::from_secs(10)) {
            out.extend_from_slice(&chunk);
        }
        let code = s.wait_exit(Duration::from_secs(5)).expect("exit");
        (out, code)
    }

    #[test]
    fn echo_and_exit_code() {
        let (out, code) = run(&["sh", "-c", "echo hi; exit 3"]);
        assert_eq!(String::from_utf8_lossy(&out), "hi\r\n");
        assert_eq!(code, 3);
    }

    #[test]
    fn initial_size_is_applied() {
        let (out, _) = run(&["sh", "-c", "stty size"]);
        assert_eq!(String::from_utf8_lossy(&out).trim(), "24 80");
    }

    #[test]
    fn spawn_failure_is_an_error() {
        assert!(PtySession::spawn(&["/nonexistent/menel".into()], 80, 24).is_err());
        assert!(PtySession::spawn(&[], 80, 24).is_err());
    }

    #[test]
    fn kill_ends_a_sleeping_session() {
        let argv: Vec<String> = ["sleep", "30"].map(String::from).to_vec();
        let (s, rx) = PtySession::spawn(&argv, 80, 24).unwrap();
        s.kill();
        assert_eq!(s.wait_exit(Duration::from_secs(5)), Some(128 + 1));
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    }
}
