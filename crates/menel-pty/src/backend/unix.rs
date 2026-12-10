//! Unix backend: a POSIX pseudo-terminal (`openpt`/`grantpt`/`unlockpt`).
//!
//! Design: the child gets the slave side as stdin/stdout/stderr and becomes a session leader
//! with the slave as its controlling terminal (`setsid` + `TIOCSCTTY` in `pre_exec`), so the
//! session id and process group id both equal the child pid and the whole tree can be signalled
//! through the group. A reader thread forwards master output into a bounded channel
//! (backpressure: when the consumer is slow the reader blocks, the PTY fills up and the child
//! blocks; bytes are never dropped) and a waiter thread reaps the child.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{Mode, OFlags, open};
use rustix::process::{
    Pid, Signal, ioctl_tiocsctty, kill_process_group, setsid, test_kill_process_group,
};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::stdio::stdin;
use rustix::termios::{Winsize, tcsetwinsize};

use crate::{Pty, PtyCommand, PtySize};

pub(crate) const NAME: &str = "openpty";

/// Chunks buffered between the reader thread and the consumer (backpressure beyond this).
const CHANNEL_CHUNKS: usize = 64;
/// Bytes read from the PTY master per `read`.
const READ_CHUNK: usize = 32 * 1024;
/// Time between SIGHUP and SIGKILL in [`UnixPty::kill`].
const KILL_GRACE: Duration = Duration::from_secs(2);
/// Longest the waiter keeps its slave descriptor after the child exits while output is still
/// unread, so a consumer that stopped reading cannot pin it forever.
const DRAIN_GRACE: Duration = Duration::from_secs(5);
/// Interval between drain checks after the child exits.
const DRAIN_POLL: Duration = Duration::from_millis(10);

/// Exit state shared with the waiter thread.
struct ExitState {
    code: Mutex<Option<u32>>,
    changed: Condvar,
}

/// A child process attached to a Unix pseudo-terminal.
///
/// All `Pty` methods take `&self` and are safe to call from different threads. Dropping the
/// value kills the process group (SIGKILL) if the child has not exited yet.
pub struct UnixPty {
    master: File,
    pid: Pid,
    exit: Arc<ExitState>,
    /// `Mutex` (which is `Sync` for `Send` contents) makes the type `Sync` without `unsafe`.
    rx: Mutex<Option<Receiver<Vec<u8>>>>,
}

fn winsize(size: PtySize) -> Winsize {
    Winsize {
        ws_row: size.rows(),
        ws_col: size.cols(),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Returns once `master` has no unread output, or after [`DRAIN_GRACE`].
fn wait_until_read(master: &OwnedFd) {
    let deadline = Instant::now() + DRAIN_GRACE;
    let zero = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    while Instant::now() < deadline {
        let mut fds = [PollFd::new(master, PollFlags::IN)];
        match poll(&mut fds, Some(&zero)) {
            Ok(0) => return,
            Ok(_) if !fds[0].revents().contains(PollFlags::IN) => return,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return,
            Ok(_) => thread::sleep(DRAIN_POLL),
        }
    }
}

/// Exit code like a shell reports it: the status code, or `128 + signal` when killed.
fn exit_code(status: ExitStatus) -> u32 {
    status
        .code()
        .map(|c| c as u32)
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0) as u32)
}

impl UnixPty {
    /// Spawns `cmd` on a new PTY of `size`.
    ///
    /// The program is resolved through `PATH` when it has no directory part. `TERM` defaults to
    /// `xterm-256color` unless the parent or `cmd.env` sets it. A program that cannot be
    /// executed is reported as an error here.
    pub fn spawn(cmd: &PtyCommand, size: PtySize) -> io::Result<Self> {
        // `OpenptFlags::CLOEXEC` exists only on Linux-like systems; elsewhere set it afterwards.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let master = {
            let fd = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
            rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
            fd
        };
        grantpt(&master)?;
        unlockpt(&master)?;
        let name = ptsname(&master, Vec::new())?;
        let slave: OwnedFd = open(
            name.as_c_str(),
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        tcsetwinsize(&slave, winsize(size))?;
        let held_slave = slave.try_clone()?;
        let drain_master = master.try_clone()?;

        let mut command = Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        if let Some(cwd) = &cmd.cwd {
            command.current_dir(cwd);
        }
        if std::env::var_os("TERM").is_none() {
            command.env("TERM", "xterm-256color");
        }
        command.envs(cmd.env.iter().map(|(k, v)| (k, v)));
        // SAFETY: the closure runs between fork and exec and only issues the async-signal-safe
        // syscalls setsid(2) and ioctl(TIOCSCTTY) through rustix; it allocates nothing and
        // takes no locks. By then std has already dup2'ed the slave onto fds 0-2.
        unsafe {
            command.pre_exec(|| {
                setsid()?;
                ioctl_tiocsctty(stdin())?;
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        // Only the waiter thread keeps a slave descriptor (`held_slave`); it lets go once the
        // child has exited and its output is read, so the master still sees EOF.
        drop(command);

        let pid = Pid::from_raw(child.id() as i32)
            .ok_or_else(|| io::Error::other("child pid out of range"))?;
        let exit = Arc::new(ExitState {
            code: Mutex::new(None),
            changed: Condvar::new(),
        });
        let waiter_exit = Arc::clone(&exit);
        thread::Builder::new()
            .name("pty-waiter".into())
            .spawn(move || {
                // On a wait error report failure as 255 so waiters never hang.
                let code = child.wait().map(exit_code).unwrap_or(255);
                *waiter_exit.code.lock().unwrap() = Some(code);
                waiter_exit.changed.notify_all();
                // macOS discards output still queued on the PTY when the last slave descriptor
                // closes, which loses the whole output of a short-lived child. Holding one until
                // the master has nothing left to read keeps that close from dropping anything.
                wait_until_read(&drain_master);
                drop(held_slave);
            })?;

        let (tx, rx) = sync_channel::<Vec<u8>>(CHANNEL_CHUNKS);
        let mut reader = File::from(master.try_clone()?);
        thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buf = vec![0u8; READ_CHUNK];
                loop {
                    match reader.read(&mut buf) {
                        // EIO on the master once the slave side closed is a normal EOF on Linux.
                        Ok(0) => break,
                        Ok(n) => {
                            if tx.send(buf[..n].to_vec()).is_err() {
                                break; // consumer gone
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            })?;

        Ok(Self {
            master: File::from(master),
            pid,
            exit,
            rx: Mutex::new(Some(rx)),
        })
    }

    fn exited(&self) -> Option<u32> {
        *self.exit.code.lock().unwrap()
    }
}

impl Pty for UnixPty {
    fn take_output(&self) -> Option<Receiver<Vec<u8>>> {
        self.rx.lock().unwrap().take()
    }

    fn write_all(&self, data: &[u8]) -> io::Result<()> {
        (&self.master).write_all(data)
    }

    fn resize(&self, size: PtySize) -> io::Result<()> {
        // The kernel delivers SIGWINCH to the foreground process group.
        tcsetwinsize(&self.master, winsize(size))?;
        Ok(())
    }

    fn child_id(&self) -> u32 {
        self.pid.as_raw_nonzero().get() as u32
    }

    fn wait(&self) -> io::Result<u32> {
        let guard = self.exit.code.lock().unwrap();
        let guard = self
            .exit
            .changed
            .wait_while(guard, |c| c.is_none())
            .unwrap();
        Ok(guard.expect("wait_while returned with a value"))
    }

    fn try_wait(&self) -> io::Result<Option<u32>> {
        Ok(self.exited())
    }

    /// Sends SIGHUP to the whole process group, then SIGKILL after a 2 s grace period if any
    /// member is still alive. Returns immediately; the escalation runs on a helper thread.
    ///
    /// Once the child has been reaped this is a no-op: its pid (the group id) may have been
    /// recycled, so signalling the group could hit unrelated processes.
    fn kill(&self) -> io::Result<()> {
        if self.exited().is_some() {
            return Ok(());
        }
        let pid = self.pid;
        // The leader is not reaped yet, so the group id is still ours.
        match kill_process_group(pid, Signal::HUP) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => {}
            Err(e) => return Err(e.into()),
        }
        thread::Builder::new()
            .name("pty-killer".into())
            .spawn(move || {
                let deadline = Instant::now() + KILL_GRACE;
                while Instant::now() < deadline {
                    if test_kill_process_group(pid).is_err() {
                        return; // group is empty
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                let _ = kill_process_group(pid, Signal::KILL);
            })?;
        Ok(())
    }
}

impl Drop for UnixPty {
    fn drop(&mut self) {
        if self.exited().is_none() {
            let _ = kill_process_group(self.pid, Signal::KILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size() -> PtySize {
        PtySize::new(24, 80).unwrap()
    }

    fn cmd(program: &str, args: &[&str]) -> PtyCommand {
        PtyCommand {
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            ..PtyCommand::default()
        }
    }

    /// Collects output until the channel disconnects (or 10 s of silence).
    fn drain(rx: &Receiver<Vec<u8>>) -> Vec<u8> {
        let mut out = Vec::new();
        while let Ok(chunk) = rx.recv_timeout(Duration::from_secs(10)) {
            out.extend_from_slice(&chunk);
        }
        out
    }

    /// Reads until `needle` appears in the accumulated output.
    fn read_until(rx: &Receiver<Vec<u8>>, acc: &mut Vec<u8>, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(acc).contains(needle) {
            assert!(
                Instant::now() < deadline,
                "timeout waiting for {needle:?}; got {:?}",
                String::from_utf8_lossy(acc)
            );
            if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
                acc.extend_from_slice(&chunk);
            }
        }
    }

    #[test]
    fn echo_and_exit_code() {
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "echo hi"]), size()).unwrap();
        let rx = pty.take_output().unwrap();
        let out = drain(&rx);
        assert_eq!(String::from_utf8_lossy(&out), "hi\r\n");
        assert_eq!(pty.wait().unwrap(), 0);
        assert_eq!(pty.try_wait().unwrap(), Some(0));
    }

    #[test]
    fn exit_codes_and_signals() {
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "exit 3"]), size()).unwrap();
        assert_eq!(pty.wait().unwrap(), 3);
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "kill -TERM $$"]), size()).unwrap();
        assert_eq!(pty.wait().unwrap(), 128 + 15);
    }

    #[test]
    fn try_wait_reports_running() {
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "read x"]), size()).unwrap();
        assert_eq!(pty.try_wait().unwrap(), None);
        assert!(pty.child_id() > 1);
        pty.write_all(b"\n").unwrap();
        assert_eq!(pty.wait().unwrap(), 0);
    }

    #[test]
    fn utf8_output_is_intact() {
        let text = "héllo → 日本語 😀";
        let pty = UnixPty::spawn(&cmd("printf", &["%s", text]), size()).unwrap();
        let rx = pty.take_output().unwrap();
        let out = drain(&rx);
        assert_eq!(String::from_utf8(out).unwrap(), text);
    }

    #[test]
    fn short_lived_output_is_not_lost() {
        // A single run only fails now and then where the kernel drops unread output (macOS).
        for i in 0..50 {
            let pty = UnixPty::spawn(&cmd("printf", &["run%s", &i.to_string()]), size()).unwrap();
            let rx = pty.take_output().unwrap();
            assert_eq!(String::from_utf8(drain(&rx)).unwrap(), format!("run{i}"));
            assert_eq!(pty.wait().unwrap(), 0);
        }
    }

    #[test]
    fn interactive_bash_roundtrip() {
        let pty = UnixPty::spawn(&cmd("bash", &["--norc"]), size()).unwrap();
        let rx = pty.take_output().unwrap();
        let mut acc = Vec::new();
        pty.write_all(b"echo $((6*7))marker\n").unwrap();
        read_until(&rx, &mut acc, "42marker");
        pty.write_all(b"exit 5\n").unwrap();
        assert_eq!(pty.wait().unwrap(), 5);
    }

    #[test]
    fn initial_size_and_resize() {
        // Not an interactive shell: line editors redraw on SIGWINCH, which raced with typed
        // input on macOS CI. `read` blocks in a plain read(2), so the resize lands while the
        // child is idle and the second `stty size` must see it.
        let script = "stty size; read x; stty size";
        let pty = UnixPty::spawn(&cmd("sh", &["-c", script]), size()).unwrap();
        let rx = pty.take_output().unwrap();
        let mut acc = Vec::new();
        read_until(&rx, &mut acc, "24 80\r\n");
        pty.resize(PtySize::new(30, 100).unwrap()).unwrap();
        pty.write_all(b"\n").unwrap();
        read_until(&rx, &mut acc, "30 100\r\n");
        assert_eq!(pty.wait().unwrap(), 0);
    }

    #[test]
    fn cwd_and_env_are_applied() {
        let mut c = cmd("sh", &["-c", "pwd; echo $MENEL_T"]);
        c.cwd = Some("/tmp".into());
        c.env = vec![("MENEL_T".into(), "v1".into())];
        let pty = UnixPty::spawn(&c, size()).unwrap();
        let rx = pty.take_output().unwrap();
        let out = String::from_utf8(drain(&rx)).unwrap();
        assert!(out.contains("/tmp\r\nv1\r\n"), "got {out:?}");
    }

    #[test]
    fn spawn_failure_is_an_error() {
        assert!(UnixPty::spawn(&cmd("/nonexistent/menel", &[]), size()).is_err());
    }

    #[test]
    fn output_survives_a_slow_consumer() {
        // ~1.3 MB, far above channel capacity: nothing may be dropped.
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "seq 1 200000"]), size()).unwrap();
        let rx = pty.take_output().unwrap();
        thread::sleep(Duration::from_millis(300));
        let out = String::from_utf8(drain(&rx)).unwrap();
        assert!(out.ends_with("200000\r\n"));
        assert_eq!(out.lines().count(), 200_000);
    }

    /// Pids of processes whose cmdline is exactly `sleep 77.3` (scan of `/proc`).
    #[cfg(target_os = "linux")]
    fn marker_sleepers() -> Vec<u32> {
        let mut v = Vec::new();
        for e in std::fs::read_dir("/proc").unwrap().flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if let Ok(raw) = std::fs::read(e.path().join("cmdline"))
                && raw == b"sleep\x0077.3\x00"
            {
                v.push(pid);
            }
        }
        v
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn kill_takes_down_the_whole_tree() {
        assert!(marker_sleepers().is_empty(), "stale marker process");
        let pty = UnixPty::spawn(&cmd("sh", &["-c", "sleep 77.3 & wait"]), size()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while marker_sleepers().is_empty() {
            assert!(Instant::now() < deadline, "sleep never started");
            thread::sleep(Duration::from_millis(20));
        }
        let t = Instant::now();
        pty.kill().unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "kill must not block"
        );
        assert_eq!(pty.wait().unwrap(), 128 + 1); // SIGHUP
        let deadline = Instant::now() + Duration::from_secs(5);
        while !marker_sleepers().is_empty() {
            assert!(Instant::now() < deadline, "descendant survived kill");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn kill_escalates_to_sigkill_when_hup_is_ignored() {
        let pty = UnixPty::spawn(
            &cmd("sh", &["-c", "trap '' HUP; while :; do sleep 0.1; done"]),
            size(),
        )
        .unwrap();
        thread::sleep(Duration::from_millis(300));
        pty.kill().unwrap();
        assert_eq!(pty.try_wait().unwrap(), None); // HUP ignored
        assert_eq!(pty.wait().unwrap(), 128 + 9);
    }
}
