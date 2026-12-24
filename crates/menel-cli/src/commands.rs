//! Command implementations and argument parsing.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use menel_client::{HostLaunch, ensure_host};
use menel_ipc::SeqTracker;
use menel_ipc::msg::{
    AgentId, AgentInfo, AttentionId, AttentionItem, ClientMsg, FEATURE_GIT, FEATURE_SCREEN,
    HostMsg, Metrics, MetricsScope, SeqCheck, SessionId, SessionInfo, SessionKind, SessionSpec,
    SessionState, Size, check_group_name,
};
use menel_ipc::transport::Connection;
use serde_json::{Value, json};

use crate::client::{CliError, Client, Recv, Stamped, host_error};
use crate::format::{self, is_active, state_str};

/// Default host name.
pub const DEFAULT_HOST: &str = "default";

/// Output streams of a command run.
pub struct Io<'a> {
    /// Standard output.
    pub out: &'a mut dyn Write,
    /// Standard error.
    pub err: &'a mut dyn Write,
}

const TOP_HELP: &str = "\
menel-cli - command-line client of the MENEL session host

Usage: menel-cli [--host NAME] <command> [args]

Commands:
  ls [--json]                      list sessions with agents, CPU% and RSS
  spawn [--name N] [--group G] [--parent ID] [--wsl DISTRO] [--cwd DIR] [--cols C] [--rows R] [--env K=V]... [--json] -- PROGRAM [ARGS...]
                                   start a session, print its id
  attach ID                        interactive attach (detach: Ctrl+] then d)
  dump ID [--seconds S] [--from-seq N]
                                   write a session's output to stdout for S seconds
  screen ID [--lines N] [--json]   print a session's screen as plain text
  send ID TEXT                     send input; escapes \\r \\n \\t \\\\ \\xHH
  kill ID                          kill a session
  forget ID                        remove a finished session from the host
  rename ID NAME                   give a session a new name
  git ID [--json]                  show the Git state of a session's folder
  worktree add ID --branch B [--base REF] [--reuse] [--json]
                                   add a worktree in a session's repository, print its path
  shutdown                         ask the host to exit
  start-host [--json]              start the host in the background if it is not running
  agents [--json]                  list detected agents
  agents replay FILE [--marks FILE] [--templates FILE] [--set KEY=VALUE]... [--verbose]
                                   replay a recorded agent trace offline and score it
  agents mark LABEL [--session ID] [--note TEXT]
                                   label what a session is really doing (for calibration)
  attention [--json]               list open attention items
  ack ID                           acknowledge an attention item
  notify [--session ID] TEXT       raise a notification (default session: MENEL_SESSION_ID)
  watch [--seconds S] [--json] [--metrics]
                                   live event feed
  wait ID... [--until STATES] [--any] [--timeout SECS] [--json]
                                   block until sessions reach a state
  up [PATH|NAME] [--json]          start the sessions declared in menel.toml (and the host)
  down [PATH|NAME] [--forget] [--json]
                                   stop the sessions of a workspace
  status [PATH|NAME] [--json]      declared vs running sessions of a workspace
  update [--check] [--yes] [--json]
                                   check for a new MENEL release and install it
  setup path add|remove DIR | setup guest [FILE] [--distro NAME]
                                   used by the Windows setup

Options:
  --host NAME   host to talk to (default: default)
  --version     print the version
  --help        help (also `menel-cli <command> --help`)

Exit codes: 0 ok, 1 error, 2 usage, 3 host not running; wait: 4 timeout, 5 session gone.
";

fn command_help(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "ls" => {
            "Usage: menel-cli ls [--json]\n\nLists sessions: id, name, kind (native | wsl:<distro>), state, size, pid, agents and\nthe last CPU% and RSS (CPU% needs two metrics samples, waited for up to 1.5 s).\n--json prints one JSON array.\n"
        }
        "spawn" => {
            "Usage: menel-cli spawn [--name N] [--group G] [--parent ID] [--wsl DISTRO] [--cwd DIR] [--cols C] [--rows R] [--env K=V]... [--json] -- PROGRAM [ARGS...]\n\nStarts a session and prints only its id. Default size 120x32, or the current terminal size\nwhen stdout is a terminal. Exit 1 with the host's message when the spawn fails.\n--env K=V adds an environment variable and may be repeated. --json prints the created session\nas one JSON object instead of the id.\n--group G puts the session in project G.\n--parent ID opens the session as a sub-agent tab of ID: same project, and by default the same\nkind and folder (the folder only when the kind is the same). Agents use `--parent \"$MENEL_SESSION_ID\"`; from WSL call\n`menel-cli.exe` and pass the variable explicitly.\n"
        }
        "attach" => {
            "Usage: menel-cli attach ID\n\nInteractive attach (needs a terminal). Detach with Ctrl+] then d. Ctrl+] twice sends a\nliteral Ctrl+]; Ctrl+] then any other key sends both.\n"
        }
        "dump" => {
            "Usage: menel-cli dump ID [--seconds S] [--from-seq N]\n\nNon-interactive attach for scripts: writes the snapshot (if any) and the output bytes to\nstdout for S seconds (default 2) or until the session exits, then one stats line on stderr:\n  dump session=<id> snapshot=<yes|no> chunks=<n> bytes=<b> first_seq=<n|-> last_seq=<n|-> gaps=<n> exited=<code|no>\nchunks/bytes/first_seq/last_seq count Output chunks only (not the snapshot); gaps counts\ndetected sequence gaps. exited is the exit code, or killed/lost/unknown, or no.\n"
        }
        "screen" => {
            "Usage: menel-cli screen ID [--lines N] [--json]\n\nPrints the screen of session ID as plain text, one line per terminal row, without escape\ncodes. --lines N prints the last N rows instead, scrollback included, up to 2000 (0, the\ndefault, is the visible screen). --json prints {\"session\",\"seq\",\"cols\",\"rows\",\"lines\"}.\n"
        }
        "send" => {
            "Usage: menel-cli send ID TEXT\n\nSends TEXT as input. Escapes: \\r \\n \\t \\\\ \\xHH. No newline is added: send 3 \"y\\r\".\n"
        }
        "kill" => "Usage: menel-cli kill ID\n",
        "forget" => {
            "Usage: menel-cli forget ID\n\nRemoves a finished (exited, killed or lost) session from the host. Refused while it runs.\n"
        }
        "rename" => {
            "Usage: menel-cli rename ID NAME

Gives a session (running or finished) a new name of 1 to 64 characters. Refused when NAME
is empty, has control characters or `/`, is already used by another session, or when the
session is a declared one (started by `menel-cli up`, named by menel.toml).
"
        }
        "git" => {
            "Usage: menel-cli git ID [--json]\n\nPrints the Git state of the folder of session ID, as the host sees it: branch (or\n`detached at <head>`), head, upstream, ahead, behind, changed, root and whether the worktree\nis linked or the main one. A debugging aid; switching branches is done in the MENEL window.\nExit 1 when the folder is not in a repository, the session has not reported its folder yet,\nor the host is too old for Git (--json prints `null` for the first two and exits 0).\n"
        }
        "worktree" => {
            "Usage: menel-cli worktree add ID --branch B [--base REF] [--reuse] [--json]\n\nAdds a Git worktree for branch B in the repository of session ID, in\n`<repo>.worktrees/<branch>` next to it, and prints its path. A branch that does not exist is\ncreated from --base. One that exists is refused unless --reuse is given: then its worktree\nis returned, or added if it has none, and --base is ignored. Nothing is overwritten or\ndeleted. --json prints {\"session\",\"branch\",\"base\",\"path\"}.\n"
        }
        "shutdown" => {
            "Usage: menel-cli shutdown\n\nAsks the host to exit and waits until it closes the connection.\n"
        }
        "start-host" => {
            "Usage: menel-cli start-host [--json]\n\nEnsures the host is running, starting `menel-host` in the background when it is not\n(waits up to 5 s). Prints `started <pid>` or `running <pid>`; --json prints\n{\"started\":true|false,\"pid\":N}. MENEL_HOST_EXE and MENEL_HOST_ARGS override the launch.\n"
        }
        "agents" => {
            "Usage: menel-cli agents [--json]\n       menel-cli agents replay FILE [--marks FILE] [--templates FILE] [--set KEY=VALUE]... [--verbose]\n       menel-cli agents mark LABEL [--session ID] [--note TEXT]\n\nWithout a subcommand, lists detected agents: id, session, kind, state, confidence, pid.\n\nreplay (no host needed): replays an agent trace (a file the host writes when\nMENEL_AGENT_TRACE is set) through the detector and prints the report with the score against\nthe marks. Marks come from --marks FILE, else from marks.jsonl next to FILE if it exists.\n--templates FILE (JSON array, the MENEL_AGENT_TEMPLATES format) REPLACES the templates of the\ntrace header; it is not merged with the built-in ones. --set KEY=VALUE overrides a detector\nsetting of the header and may be repeated (keys: quiet_window_ms, idle_window_ms,\nbusy_cpu_percent, exit_grace_ms, hint_grace_ms). --verbose adds detail to the report.\n\nmark (no host needed): appends a label (working | waiting | idle | done | failed) with an\noptional --note to marks.jsonl in the directory MENEL_AGENT_TRACE (created if missing). The\nsession is --session ID, else MENEL_SESSION_ID (set in every MENEL session). Prints\n`marked session <id> <label>`. See docs/guide/calibration.md.\n"
        }
        "attention" => {
            "Usage: menel-cli attention [--json]\n\nLists open attention items: id, kind, session, agent, text, age.\n"
        }
        "ack" => "Usage: menel-cli ack ID\n\nMarks an attention item as handled.\n",
        "notify" => {
            "Usage: menel-cli notify [--session ID] TEXT\n\nRaises a user-visible notification (for agent hooks). Without --session the session is\nMENEL_SESSION_ID when set (the host sets it in every session), else none.\n"
        }
        "watch" => {
            "Usage: menel-cli watch [--seconds S] [--json] [--metrics]\n\nPrints one line per event until S seconds pass (default: until the host closes).\n--json prints NDJSON; --metrics also prints Metrics samples.\n"
        }
        "wait" => {
            "Usage: menel-cli wait ID... [--until STATES] [--any] [--timeout SECS] [--json]\n\nBlocks until every session has reached one of STATES (with --any: the first one). A state\ncounts once reached, even if the session changes afterwards. STATES is a comma-separated\nlist of working, waiting, idle, done, failed and exited (default: waiting,idle,done,failed).\nThe state is the one of the session's agent (a running session without one is working); an\nended process is done with exit code 0 and failed otherwise, and also matches exited.\nA restarted session is followed to its new id. --timeout SECS gives up after SECS seconds.\nPrints `ID NAME STATE [exit=N]` per session, also on timeout; --json prints an array of\n{\"id\",\"name\",\"state\",\"exit_code\",\"reached\"}.\nExit 0 condition met, 1 error, 2 usage, 3 host not running, 4 timeout, 5 a session is gone\n(unknown, removed or lost).\n"
        }
        "up" => {
            "Usage: menel-cli up [PATH|NAME] [--json]\n\nPATH is a directory holding menel.toml or the file itself (default: .) or NAME\n(a workspace in <config>/workspaces/). Starts the host if it is not running and spawns every\ndeclared session that is not already running, parents first (a child opens as a sub-agent tab\nof its parent); the sessions join the project `<workspace>`. Prints SESSION ACTION ID with\nACTION started, running, failed: <message> or skipped: parent failed, preceded by `host started (pid N)` when it started the host.\n--json prints {\"host_started\":bool,\"sessions\":[{\"name\",\"action\",\"id\",\"error\"}]}.\nExit 0 if nothing failed, 1 if a session failed or was skipped, 2 for a usage or menel.toml error.\n"
        }
        "down" => {
            "Usage: menel-cli down [PATH|NAME] [--forget] [--json]\n\nPATH or NAME (a workspace in <config>/workspaces/). Kills the running sessions of the\nproject `<workspace>`, children before parents (waits up to 5 s for them to end). With\n--forget also removes the finished ones of that workspace from the host. Never starts the\nhost: exit 3 when it is not running. Prints SESSION RESULT.\n"
        }
        "status" => {
            "Usage: menel-cli status [PATH|NAME] [--json]\n\nPATH or NAME (a workspace in <config>/workspaces/). Prints SESSION STATE ID AGENT for every\nsession declared in menel.toml (`not running` when\nthe host has none; children are indented with `↳`) and for the other sessions of the project `<workspace>` that are not declared\n(marked `(undeclared)`). Without a host every session is `not running` (exit 0).\n"
        }
        "update" => {
            "Usage: menel-cli update [--check] [--yes] [--json]\n\nLooks for a newer MENEL release on GitHub and installs it into the folder of this\nmenel-cli. It stops the session host first only when the new release speaks another\nprotocol, which ends the running sessions; it says so and asks before doing it.\n  --check   only report whether a newer release exists\n  --yes     install without asking\n  --json    with --check: print {\"current\",\"latest\",\"restarts_host\",\"notes\"}\n"
        }
        "setup" => {
            "Usage: menel-cli setup path add|remove DIR\n       menel-cli setup guest [FILE] [--distro NAME]\n\nSteps the Windows setup runs (ADR-0011). `path` adds or removes DIR on the user's Path.\n`guest` installs the Linux menel-guest FILE (default: the copy next to menel-cli) into every\nWSL distro but Docker Desktop's, or only into NAME with --distro. Exit 1 when no distro got it.\n"
        }
        _ => return None,
    })
}

/// Parsed command arguments.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    flags: Vec<String>,
    opts: HashMap<String, String>,
    multi: HashMap<String, Vec<String>>,
    pub(crate) pos: Vec<String>,
    rest: Vec<String>,
}

impl Parsed {
    pub(crate) fn flag(&self, n: &str) -> bool {
        self.flags.iter().any(|f| f == n)
    }

    pub(crate) fn opt(&self, n: &str) -> Option<&str> {
        self.opts.get(n).map(String::as_str)
    }

    /// Every value of a repeatable option, in command-line order.
    pub(crate) fn multi(&self, n: &str) -> &[String] {
        self.multi.get(n).map_or(&[], Vec::as_slice)
    }

    fn num<T: std::str::FromStr>(&self, n: &str) -> Result<Option<T>, CliError> {
        self.opt(n)
            .map(|v| {
                v.parse::<T>()
                    .map_err(|_| CliError::usage(format!("invalid value `{v}` for --{n}")))
            })
            .transpose()
    }

    /// Exactly `n` positionals.
    pub(crate) fn exact(&self, cmd: &str, n: usize) -> Result<(), CliError> {
        if self.pos.len() == n {
            Ok(())
        } else {
            Err(CliError::usage(format!(
                "`{cmd}` takes {n} argument(s), got {}; see `menel-cli {cmd} --help`",
                self.pos.len()
            )))
        }
    }
}

pub(crate) fn parse(
    cmd: &str,
    args: &[String],
    flags: &[&str],
    opts: &[&str],
) -> Result<Parsed, CliError> {
    parse_multi(cmd, args, flags, opts, &[])
}

/// Like [`parse`], with `multi` options that may be repeated (all values are kept, see
/// [`Parsed::multi`]).
pub(crate) fn parse_multi(
    cmd: &str,
    args: &[String],
    flags: &[&str],
    opts: &[&str],
    multi: &[&str],
) -> Result<Parsed, CliError> {
    let mut p = Parsed::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            p.rest = it.by_ref().cloned().collect();
            break;
        }
        let Some(long) = a.strip_prefix("--") else {
            p.pos.push(a.clone());
            continue;
        };
        let (name, inline) = match long.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (long, None),
        };
        if flags.contains(&name) && inline.is_none() {
            p.flags.push(name.to_string());
        } else if opts.contains(&name) || multi.contains(&name) {
            let v = match inline {
                Some(v) => v,
                None => it
                    .next()
                    .cloned()
                    .ok_or_else(|| CliError::usage(format!("--{name} needs a value")))?,
            };
            if multi.contains(&name) {
                p.multi.entry(name.to_string()).or_default().push(v);
            } else {
                p.opts.insert(name.to_string(), v);
            }
        } else {
            return Err(CliError::usage(format!(
                "unknown option `{a}` for `{cmd}`; see `menel-cli {cmd} --help`"
            )));
        }
    }
    Ok(p)
}

pub(crate) fn session_id(s: &str) -> Result<SessionId, CliError> {
    s.parse::<u64>()
        .map(SessionId)
        .map_err(|_| CliError::usage(format!("invalid session id `{s}`")))
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn put(out: &mut dyn Write, s: &str) -> Result<(), CliError> {
    out.write_all(s.as_bytes())
        .and_then(|()| out.flush())
        // A closed stdout (for example `| head`) ends the command quietly.
        .map_err(|_| CliError {
            code: 0,
            msg: String::new(),
        })
}

/// Runs one command line (without the program name) and returns the process exit code.
pub fn run(args: &[String], io: &mut Io) -> i32 {
    match run_inner(args, io) {
        Ok(()) => 0,
        Err(e) => {
            if !e.msg.is_empty() {
                let _ = writeln!(io.err, "menel-cli: {}", e.msg);
            }
            e.code
        }
    }
}

fn run_inner(args: &[String], io: &mut Io) -> Result<(), CliError> {
    let mut host = DEFAULT_HOST.to_string();
    let mut i = 0;
    let mut cmd = None;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => return put(io.out, &format!("{}\n", env!("CARGO_PKG_VERSION"))),
            "--help" | "-h" => return put(io.out, TOP_HELP),
            "--host" => {
                i += 1;
                host = args
                    .get(i)
                    .cloned()
                    .ok_or_else(|| CliError::usage("--host needs a name"))?;
            }
            s if s.starts_with("--host=") => host = s["--host=".len()..].to_string(),
            s if s.starts_with('-') => {
                return Err(CliError::usage(format!(
                    "unknown option `{s}`; see `menel-cli --help`"
                )));
            }
            _ => {
                cmd = Some(i);
                break;
            }
        }
        i += 1;
    }
    if host.is_empty() {
        return Err(CliError::usage("host name must not be empty"));
    }
    let Some(ci) = cmd else {
        return Err(CliError::usage("missing command; see `menel-cli --help`"));
    };
    let name = args[ci].as_str();
    let rest = &args[ci + 1..];
    let Some(help) = command_help(name) else {
        return Err(CliError::usage(format!(
            "unknown command `{name}`; see `menel-cli --help`"
        )));
    };
    let before_dd = rest.iter().take_while(|a| *a != "--");
    if before_dd.into_iter().any(|a| a == "--help" || a == "-h") {
        return put(io.out, help);
    }
    match name {
        "ls" => cmd_ls(&host, rest, io),
        "spawn" => cmd_spawn(&host, rest, io),
        "attach" => {
            let p = parse(name, rest, &[], &[])?;
            p.exact(name, 1)?;
            crate::attach::attach(&host, session_id(&p.pos[0])?, io.err)
        }
        "dump" => cmd_dump(&host, rest, io),
        "screen" => cmd_screen(&host, rest, io),
        "send" => cmd_send(&host, rest),
        "kill" => {
            let p = parse(name, rest, &[], &[])?;
            p.exact(name, 1)?;
            let session = session_id(&p.pos[0])?;
            let mut c = Client::connect(&host, "menel-cli")?;
            c.send(ClientMsg::Kill { session })?;
            c.list().map(|_| ()).map_err(CliError::from)
        }
        "forget" => {
            let p = parse(name, rest, &[], &[])?;
            p.exact(name, 1)?;
            let session = session_id(&p.pos[0])?;
            let mut c = Client::connect(&host, "menel-cli")?;
            c.send(ClientMsg::Forget { session })?;
            c.list().map(|_| ()).map_err(CliError::from)
        }
        "rename" => {
            let p = parse(name, rest, &[], &[])?;
            p.exact(name, 2)?;
            let session = session_id(&p.pos[0])?;
            let mut c = Client::connect(&host, "menel-cli")?;
            c.send(ClientMsg::Rename {
                session,
                name: p.pos[1].clone(),
            })?;
            // A rename to the current name is silent, so the `List` barrier ends the wait.
            c.list().map(|_| ()).map_err(CliError::from)
        }
        "git" => cmd_git(&host, rest, io),
        "worktree" => crate::worktree::cmd_worktree(&host, rest, io),
        "shutdown" => cmd_shutdown(&host, rest),
        "start-host" => cmd_start_host(&host, rest, io),
        "agents" => match rest.first().map(String::as_str) {
            Some("replay") => crate::calibrate::cmd_replay(&rest[1..], io),
            Some("mark") => crate::calibrate::cmd_mark(&rest[1..], io),
            _ => cmd_agents(&host, rest, io),
        },
        "attention" => cmd_attention(&host, rest, io),
        "ack" => {
            let p = parse(name, rest, &[], &[])?;
            p.exact(name, 1)?;
            let id = p.pos[0]
                .parse::<u64>()
                .map(AttentionId)
                .map_err(|_| CliError::usage(format!("invalid attention id `{}`", p.pos[0])))?;
            let mut c = Client::connect(&host, "menel-cli")?;
            c.send(ClientMsg::AckAttention { id })?;
            c.list().map(|_| ()).map_err(CliError::from)
        }
        "notify" => {
            let p = parse(name, rest, &[], &["session"])?;
            p.exact(name, 1)?;
            let session = crate::calibrate::session_from(
                p.opt("session"),
                crate::calibrate::env_session().as_deref(),
            )?;
            let mut c = Client::connect(&host, "menel-cli")?;
            c.send(ClientMsg::Notify {
                session,
                text: p.pos[0].clone(),
            })?;
            c.list().map(|_| ()).map_err(CliError::from)
        }
        "watch" => cmd_watch(&host, rest, io),
        "wait" => crate::wait::cmd_wait(&host, rest, io),
        "up" => crate::workspace::cmd_up(&host, rest, io),
        "down" => crate::workspace::cmd_down(&host, rest, io),
        "status" => crate::workspace::cmd_status(&host, rest, io),
        "update" => crate::update::cmd_update(&host, rest, io),
        "setup" => crate::setup::cmd_setup(rest, io),
        _ => unreachable!("command_help covers every command"),
    }
}

// ----- shared tables -------------------------------------------------------------------

/// Agents as the host reports them, kept current from `Agents` and agent events.
#[derive(Default)]
pub(crate) struct AgentTable {
    pub(crate) agents: BTreeMap<AgentId, AgentInfo>,
    pub(crate) seen_snapshot: bool,
}

impl AgentTable {
    /// Applies a message; true when it concerned agents.
    pub(crate) fn apply(&mut self, m: &HostMsg) -> bool {
        match m {
            HostMsg::Agents(v) => {
                self.seen_snapshot = true;
                self.agents = v.iter().map(|a| (a.id, a.clone())).collect();
            }
            HostMsg::AgentDetected(a) => {
                self.agents.insert(a.id, a.clone());
            }
            HostMsg::AgentState {
                agent,
                state,
                confidence,
            } => {
                if let Some(a) = self.agents.get_mut(agent) {
                    a.state = *state;
                    a.confidence = *confidence;
                }
            }
            HostMsg::AgentGone { agent } => {
                self.agents.remove(agent);
            }
            _ => return false,
        }
        true
    }
}

type Sample = (Instant, Metrics);

/// First and last metrics sample per session.
#[derive(Default)]
struct MetricsTable {
    samples: HashMap<SessionId, (Sample, Sample)>,
}

impl MetricsTable {
    fn apply(&mut self, at: Instant, m: &HostMsg) {
        if let HostMsg::Metrics(x) = m
            && let MetricsScope::Session(id) = x.scope
        {
            self.samples
                .entry(id)
                .and_modify(|e| e.1 = (at, *x))
                .or_insert(((at, *x), (at, *x)));
        }
    }

    fn cpu(&self, id: SessionId) -> Option<f64> {
        let (a, b) = self.samples.get(&id)?;
        format::cpu_percent((a.0, a.1.cpu_ms), (b.0, b.1.cpu_ms))
    }

    fn rss(&self, id: SessionId) -> Option<u64> {
        self.samples.get(&id).map(|s| s.1.1.rss_bytes)
    }
}

// ----- ls --------------------------------------------------------------------------------

fn cmd_ls(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("ls", args, &["json"], &[])?;
    p.exact("ls", 0)?;
    let mut c = Client::connect(host, "menel-cli")?;
    let (mut sessions, side) = c.list()?;
    sessions.sort_by_key(|s| s.id);
    let mut agents = AgentTable::default();
    let mut metrics = MetricsTable::default();
    for (at, m) in &side {
        agents.apply(m);
        metrics.apply(*at, m);
    }
    let active: Vec<SessionId> = sessions
        .iter()
        .filter(|s| is_active(&s.state))
        .map(|s| s.id)
        .collect();
    let start = Instant::now();
    let deadline = start + Duration::from_millis(1500);
    loop {
        let metrics_done = active.iter().all(|id| metrics.cpu(*id).is_some());
        let agents_done = agents.seen_snapshot || start.elapsed() >= Duration::from_millis(150);
        if metrics_done && agents_done {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match c.recv(left) {
            Recv::Msg((at, m)) => {
                agents.apply(&m);
                metrics.apply(at, &m);
            }
            Recv::Timeout | Recv::Closed => break,
        }
    }
    let agents_of = |id: SessionId| -> Vec<&AgentInfo> {
        agents.agents.values().filter(|a| a.session == id).collect()
    };
    if p.flag("json") {
        let arr: Vec<Value> = sessions
            .iter()
            .map(|s| {
                let mut v = format::session_json(s);
                v["agents"] = agents_of(s.id)
                    .iter()
                    .map(|a| {
                        json!({
                            "id": a.id.0,
                            "kind": a.kind.0,
                            "state": format::agent_state_str(a.state),
                        })
                    })
                    .collect();
                v["cpu_percent"] = json!(metrics.cpu(s.id).map(|x| (x * 10.0).round() / 10.0));
                v["rss_bytes"] = json!(metrics.rss(s.id));
                v
            })
            .collect();
        return put(io.out, &format!("{}\n", Value::Array(arr)));
    }
    let rows: Vec<Vec<String>> = sessions
        .iter()
        .map(|s| {
            let ag = agents_of(s.id);
            let ag = if ag.is_empty() {
                "-".to_string()
            } else {
                ag.iter()
                    .map(|a| format!("{}:{}", a.kind.0, format::agent_state_str(a.state)))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            vec![
                s.id.0.to_string(),
                s.group.clone().unwrap_or_else(|| "-".into()),
                s.name.clone(),
                s.parent.map_or("-".into(), |p| p.0.to_string()),
                format::kind_str(&s.kind),
                state_str(&s.state),
                format!("{}x{}", s.size.cols, s.size.rows),
                s.pid.map_or("-".into(), |p| p.to_string()),
                ag,
                metrics.cpu(s.id).map_or("-".into(), |x| format!("{x:.1}")),
                metrics.rss(s.id).map_or("-".into(), format::bytes_str),
                s.cwd.clone().unwrap_or_else(|| "-".into()),
            ]
        })
        .collect();
    put(
        io.out,
        &format::render_table(
            &[
                "ID", "PROJECT", "NAME", "PARENT", "KIND", "STATE", "SIZE", "PID", "AGENTS",
                "CPU%", "RSS", "CWD",
            ],
            &rows,
        ),
    )
}

// ----- spawn -----------------------------------------------------------------------------

fn cmd_spawn(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse_multi(
        "spawn",
        args,
        &["json"],
        &["name", "group", "parent", "wsl", "cwd", "cols", "rows"],
        &["env"],
    )?;
    p.exact("spawn", 0)?;
    let Some((program, prog_args)) = p.rest.split_first() else {
        return Err(CliError::usage(
            "spawn needs `-- PROGRAM [ARGS...]`; see `menel-cli spawn --help`",
        ));
    };
    let (mut cols, mut rows) = (120u16, 32u16);
    if std::io::stdout().is_terminal()
        && let Ok((c, r)) = crossterm::terminal::size()
        && c > 0
        && r > 0
    {
        (cols, rows) = (c, r);
    }
    cols = p.num("cols")?.unwrap_or(cols);
    rows = p.num("rows")?.unwrap_or(rows);
    let parent = p.opt("parent").map(session_id).transpose()?;
    let env = p
        .multi("env")
        .iter()
        .map(|v| env_var(v))
        .collect::<Result<Vec<_>, _>>()?;
    let mut c = Client::connect(host, "menel-cli")?;
    let parent_info = match parent {
        Some(id) => {
            let (all, _) = c.list()?;
            Some(
                all.into_iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| CliError::error(format!("no session {}", id.0)))?,
            )
        }
        None => None,
    };
    let kind = match (p.opt("wsl"), &parent_info) {
        (Some(d), _) => SessionKind::Wsl { distro: d.into() },
        (None, Some(par)) => par.kind.clone(),
        (None, None) => SessionKind::Native,
    };
    // The parent's folder is a path in its own system: a child on another one starts in its
    // default folder instead of failing with a path that does not exist there.
    let cwd = p.opt("cwd").map(str::to_string).or_else(|| {
        parent_info
            .as_ref()
            .filter(|par| par.kind == kind)
            .and_then(|par| par.cwd.clone())
    });
    let name = p.opt("name").map(str::to_string).unwrap_or_else(|| {
        program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_string()
    });
    let spec = SessionSpec {
        name,
        kind,
        program: program.clone(),
        args: prog_args.to_vec(),
        cwd,
        env,
        size: Size { cols, rows },
        group: p.opt("group").map(str::to_string),
        parent,
        declared: false,
        color: None,
    };
    let info = spawn_and_wait(&mut c, &spec)?.map_err(CliError::error)?;
    if p.flag("json") {
        put(io.out, &format!("{}\n", format::session_json(&info)))
    } else {
        put(io.out, &format!("{}\n", info.id.0))
    }
}

fn env_var(arg: &str) -> Result<(String, String), CliError> {
    match arg.split_once('=') {
        Some((k, v)) if !k.is_empty() => Ok((k.to_string(), v.to_string())),
        _ => Err(CliError::usage(format!("--env needs K=V, got `{arg}`"))),
    }
}

/// Whether a `SessionCreated`, which every client receives, is the one `spec` asked for. Two
/// requests with the same name, parent and project cannot be told apart.
fn answers(info: &SessionInfo, spec: &SessionSpec) -> bool {
    info.name == spec.name
        && info.parent == spec.parent
        // A child may inherit the project from its parent, and the host refuses any other.
        && (spec.parent.is_some()
            || info.group
                == spec
                    .group
                    .as_deref()
                    .and_then(|g| check_group_name(g).ok()))
}

/// Sends `Spawn` and waits for its `SessionCreated`; `Ok(Err(msg))` is a refusal by the host.
pub(crate) fn spawn_and_wait(
    c: &mut Client,
    spec: &SessionSpec,
) -> Result<Result<SessionInfo, String>, CliError> {
    c.send(ClientMsg::Spawn(spec.clone()))?;
    loop {
        match c.recv(Duration::from_secs(30)) {
            Recv::Msg((_, HostMsg::SessionCreated(info))) if answers(&info, spec) => {
                return Ok(Ok(info));
            }
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Ok(Err(format!("{message} ({code:?})")));
            }
            Recv::Msg(_) => {}
            Recv::Timeout => return Ok(Err("host did not answer Spawn".into())),
            Recv::Closed => return Err(CliError::error("host closed the connection")),
        }
    }
}

// ----- dump / send -----------------------------------------------------------------------

/// How a session ended, for the dump stats line.
fn exit_str(s: &SessionState) -> String {
    match s {
        SessionState::Exited(Some(c)) => c.to_string(),
        SessionState::Exited(None) => "unknown".into(),
        SessionState::Killed => "killed".into(),
        SessionState::Lost => "lost".into(),
        _ => "no".into(),
    }
}

fn cmd_dump(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("dump", args, &[], &["seconds", "from-seq"])?;
    p.exact("dump", 1)?;
    let session = session_id(&p.pos[0])?;
    let secs: f64 = p.num("seconds")?.unwrap_or(2.0);
    if !secs.is_finite() || secs < 0.0 {
        return Err(CliError::usage("--seconds must be a non-negative number"));
    }
    let from_seq: Option<u64> = p.num("from-seq")?;
    let mut c = Client::connect(host, "menel-cli")?;
    c.send(ClientMsg::Attach { session, from_seq })?;
    // The reply to List also tells whether the session has already ended.
    c.send(ClientMsg::List)?;

    let deadline = Instant::now() + Duration::from_secs_f64(secs);
    let (mut snapshot, mut chunks, mut bytes, mut gaps) = (false, 0u64, 0u64, 0u64);
    let (mut first, mut last): (Option<u64>, Option<u64>) = (None, None);
    let mut tracker = SeqTracker::new();
    let mut exited = "no".to_string();
    let mut drain_until: Option<Instant> = None;
    loop {
        let limit = drain_until.unwrap_or(deadline);
        let left = limit.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Recv::Msg((_, m)) = c.recv(left) else {
            break;
        };
        match m {
            HostMsg::Snapshot {
                session: s,
                seq,
                vt,
                ..
            } if s == session => {
                snapshot = true;
                tracker = SeqTracker::starting_after(seq);
                io.out.write_all(&vt).map_err(|_| CliError {
                    code: 0,
                    msg: String::new(),
                })?;
            }
            HostMsg::Output {
                session: s,
                seq,
                bytes: b,
            } if s == session => match tracker.observe(seq) {
                SeqCheck::Duplicate => {}
                check => {
                    if matches!(check, SeqCheck::Gap { .. }) {
                        gaps += 1;
                    }
                    chunks += 1;
                    bytes += b.len() as u64;
                    first.get_or_insert(seq);
                    last = Some(seq);
                    io.out.write_all(&b).map_err(|_| CliError {
                        code: 0,
                        msg: String::new(),
                    })?;
                }
            },
            HostMsg::SessionState { session: s, state } if s == session && !is_active(&state) => {
                exited = exit_str(&state);
                drain_until = Some(Instant::now() + Duration::from_millis(200));
            }
            HostMsg::Sessions(v) => {
                if let Some(i) = v.iter().find(|i| i.id == session)
                    && !is_active(&i.state)
                    && drain_until.is_none()
                {
                    exited = exit_str(&i.state);
                    drain_until = Some(Instant::now() + Duration::from_millis(200));
                }
            }
            HostMsg::Error { code, message } => return Err(host_error(code, &message)),
            _ => {}
        }
    }
    let _ = io.out.flush();
    let _ = c.send(ClientMsg::Detach { session });
    let n = |v: Option<u64>| v.map_or("-".to_string(), |x| x.to_string());
    let _ = writeln!(
        io.err,
        "dump session={} snapshot={} chunks={chunks} bytes={bytes} first_seq={} last_seq={} gaps={gaps} exited={exited}",
        session.0,
        if snapshot { "yes" } else { "no" },
        n(first),
        n(last),
    );
    Ok(())
}

/// How long to wait for the host's `ScreenText` answer.
const SCREEN_WAIT: Duration = Duration::from_secs(5);

fn cmd_screen(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("screen", args, &["json"], &["lines"])?;
    p.exact("screen", 1)?;
    let session = session_id(&p.pos[0])?;
    let lines: u32 = p.num("lines")?.unwrap_or(0);
    let mut c = Client::connect(host, "menel-cli")?;
    if !c.features().iter().any(|f| f == FEATURE_SCREEN) {
        return Err(CliError::error("the host is too old for screen"));
    }
    c.send(ClientMsg::ScreenText { session, lines })?;
    let deadline = Instant::now() + SCREEN_WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match c.recv(left) {
            Recv::Msg((
                _,
                HostMsg::ScreenText {
                    session: s,
                    seq,
                    cols,
                    rows,
                    lines,
                },
            )) if s == session => {
                let out = if p.flag("json") {
                    let v = json!({
                        "session": s.0,
                        "seq": seq,
                        "cols": cols,
                        "rows": rows,
                        "lines": lines,
                    });
                    format!("{v}\n")
                } else {
                    lines.iter().map(|l| format!("{l}\n")).collect()
                };
                return put(io.out, &out);
            }
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg(_) => {}
            Recv::Timeout => return Err(CliError::error("the host did not answer in time")),
            Recv::Closed => return Err(CliError::error("the host closed the connection")),
        }
    }
}

fn cmd_send(host: &str, args: &[String]) -> Result<(), CliError> {
    let p = parse("send", args, &[], &[])?;
    p.exact("send", 2)?;
    let session = session_id(&p.pos[0])?;
    let bytes = format::unescape(&p.pos[1]).map_err(CliError::usage)?;
    let mut c = Client::connect(host, "menel-cli")?;
    c.send(ClientMsg::Input { session, bytes })?;
    c.list().map(|_| ()).map_err(CliError::from)
}

fn cmd_shutdown(host: &str, args: &[String]) -> Result<(), CliError> {
    let p = parse("shutdown", args, &[], &[])?;
    p.exact("shutdown", 0)?;
    let mut c = Client::connect(host, "menel-cli")?;
    c.send(ClientMsg::Shutdown)?;
    // The connection closes when the host process exits; an in-process host (tests) keeps it
    // open, so also treat "cannot connect any more" as done.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if Instant::now() >= deadline {
            return Err(CliError::error("host did not exit within 15 s"));
        }
        match c.recv(Duration::from_millis(100)) {
            Recv::Closed => return Ok(()),
            Recv::Timeout => {
                if Connection::connect(host).is_err() {
                    return Ok(());
                }
            }
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg(_) => {}
        }
    }
}

fn cmd_start_host(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("start-host", args, &["json"], &[])?;
    p.exact("start-host", 0)?;
    let launch = HostLaunch::default_for(host)?;
    let (c, started) = ensure_host(host, "cli:start-host", &launch, Duration::from_secs(5))?;
    let pid = c.host_pid;
    if p.flag("json") {
        put(
            io.out,
            &format!("{}\n", json!({ "started": started, "pid": pid })),
        )
    } else {
        put(
            io.out,
            &format!("{} {pid}\n", if started { "started" } else { "running" }),
        )
    }
}

// ----- agents / attention ----------------------------------------------------------------

/// Reads messages until none that `relevant` accepts arrived for `quiet` (hard cap 5 s).
fn collect_quiet(c: &Client, quiet: Duration, mut handle: impl FnMut(&Stamped) -> bool) {
    let cap = Instant::now() + Duration::from_secs(5);
    let mut last_relevant = Instant::now();
    loop {
        let now = Instant::now();
        let left = (last_relevant + quiet)
            .min(cap)
            .saturating_duration_since(now);
        if left.is_zero() {
            return;
        }
        match c.recv(left) {
            Recv::Msg(m) => {
                if handle(&m) {
                    last_relevant = Instant::now();
                }
            }
            Recv::Timeout | Recv::Closed => return,
        }
    }
}

fn cmd_agents(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("agents", args, &["json"], &[])?;
    p.exact("agents", 0)?;
    let mut c = Client::connect(host, "menel-cli")?;
    let (_, side) = c.list()?;
    let mut table = AgentTable::default();
    for (_, m) in &side {
        table.apply(m);
    }
    collect_quiet(&c, Duration::from_millis(500), |(_, m)| table.apply(m));
    let list: Vec<&AgentInfo> = table.agents.values().collect();
    if p.flag("json") {
        let arr: Vec<Value> = list.iter().map(|a| format::agent_json(a)).collect();
        return put(io.out, &format!("{}\n", Value::Array(arr)));
    }
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|a| {
            vec![
                a.id.0.to_string(),
                a.session.0.to_string(),
                a.kind.0.clone(),
                format::agent_state_str(a.state).into(),
                format::confidence_str(a.confidence).into(),
                a.pid.to_string(),
            ]
        })
        .collect();
    put(
        io.out,
        &format::render_table(
            &["ID", "SESSION", "KIND", "STATE", "CONFIDENCE", "PID"],
            &rows,
        ),
    )
}

/// How long to wait for the host's `GitStatus` answer; the host's own git timeout is shorter.
const GIT_WAIT: Duration = Duration::from_secs(7);

fn cmd_git(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("git", args, &["json"], &[])?;
    p.exact("git", 1)?;
    let session = session_id(&p.pos[0])?;
    let mut c = Client::connect(host, "menel-cli")?;
    if !c.features().iter().any(|f| f == FEATURE_GIT) {
        return Err(CliError::error(
            "this host does not support git (update MENEL)",
        ));
    }
    c.send(ClientMsg::GitStatus { session })?;
    let deadline = Instant::now() + GIT_WAIT;
    let info = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match c.recv(left) {
            Recv::Msg((_, HostMsg::GitStatus { session: s, info })) if s == session => break info,
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg(_) => {}
            Recv::Timeout => return Err(CliError::error("the host did not answer in time")),
            Recv::Closed => return Err(CliError::error("the host closed the connection")),
        }
    };
    if p.flag("json") {
        return put(io.out, &format::git_json(info.as_ref()));
    }
    match info {
        Some(g) => put(io.out, &format::git_text(&g)),
        None => Err(CliError::error(
            "not a git repository (or the session has not reported its folder)",
        )),
    }
}

fn cmd_attention(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("attention", args, &["json"], &[])?;
    p.exact("attention", 0)?;
    let mut c = Client::connect(host, "menel-cli")?;
    let (_, side) = c.list()?;
    let mut items: BTreeMap<AttentionId, AttentionItem> = BTreeMap::new();
    let mut apply = |m: &HostMsg| match m {
        HostMsg::Attention(i) => {
            items.insert(i.id, i.clone());
            true
        }
        HostMsg::AttentionResolved { id } => {
            items.remove(id);
            true
        }
        _ => false,
    };
    for (_, m) in &side {
        apply(m);
    }
    collect_quiet(&c, Duration::from_millis(500), |(_, m)| apply(m));
    let now = now_ms();
    if p.flag("json") {
        let arr: Vec<Value> = items
            .values()
            .map(|i| format::attention_json(i, now))
            .collect();
        return put(io.out, &format!("{}\n", Value::Array(arr)));
    }
    let rows: Vec<Vec<String>> = items
        .values()
        .map(|i| {
            vec![
                i.id.0.to_string(),
                format::attention_kind_str(i.kind).into(),
                i.session.0.to_string(),
                i.agent.map_or("-".into(), |a| a.0.to_string()),
                format::age(now.saturating_sub(i.ts_ms)),
                i.text.clone(),
            ]
        })
        .collect();
    put(
        io.out,
        &format::render_table(&["ID", "KIND", "SESSION", "AGENT", "AGE", "TEXT"], &rows),
    )
}

// ----- watch -----------------------------------------------------------------------------

/// Event name, JSON fields and human detail for a host message worth printing.
fn event_of(m: &HostMsg, metrics: bool, now: u64) -> Option<(&'static str, Value, String)> {
    Some(match m {
        HostMsg::SessionCreated(i) => (
            "session_created",
            format::session_json(i),
            format!(
                "session={} name={} kind={}",
                i.id.0,
                i.name,
                format::kind_str(&i.kind)
            ),
        ),
        HostMsg::SessionState { session, state } => {
            let code = match state {
                SessionState::Exited(c) => *c,
                _ => None,
            };
            let name = if matches!(state, SessionState::Exited(_)) {
                "exited".to_string()
            } else {
                state_str(state)
            };
            let ev = if matches!(state, SessionState::Exited(_)) {
                "exited"
            } else {
                "session_state"
            };
            (
                ev,
                json!({"session": session.0, "state": name, "exit_code": code}),
                format!("session={} state={}", session.0, state_str(state)),
            )
        }
        HostMsg::AgentDetected(a) => (
            "agent_detected",
            format::agent_json(a),
            format!(
                "agent={} session={} kind={} state={} confidence={} pid={}",
                a.id.0,
                a.session.0,
                a.kind.0,
                format::agent_state_str(a.state),
                format::confidence_str(a.confidence),
                a.pid
            ),
        ),
        HostMsg::AgentState {
            agent,
            state,
            confidence,
        } => (
            "agent_state",
            json!({
                "agent": agent.0,
                "state": format::agent_state_str(*state),
                "confidence": format::confidence_str(*confidence),
            }),
            format!(
                "agent={} state={} confidence={}",
                agent.0,
                format::agent_state_str(*state),
                format::confidence_str(*confidence)
            ),
        ),
        HostMsg::AgentGone { agent } => (
            "agent_gone",
            json!({"agent": agent.0}),
            format!("agent={}", agent.0),
        ),
        HostMsg::Attention(i) => (
            "attention",
            format::attention_json(i, now),
            format!(
                "id={} kind={} session={} agent={} text={:?}",
                i.id.0,
                format::attention_kind_str(i.kind),
                i.session.0,
                i.agent.map_or("-".into(), |a| a.0.to_string()),
                i.text
            ),
        ),
        HostMsg::SessionRenamed { session, name } => (
            "session_renamed",
            json!({"session": session.0, "name": name}),
            format!("session={} name={name}", session.0),
        ),
        HostMsg::SessionCwd { session, cwd } => (
            "session_cwd",
            json!({"session": session.0, "cwd": cwd}),
            format!("session={} cwd={cwd}", session.0),
        ),
        HostMsg::Bell { session } => (
            "bell",
            json!({"session": session.0}),
            format!("session={}", session.0),
        ),
        HostMsg::AttentionResolved { id } => (
            "attention_resolved",
            json!({"id": id.0}),
            format!("id={}", id.0),
        ),
        HostMsg::Metrics(x) if metrics => {
            let scope = match x.scope {
                MetricsScope::Session(s) => format!("session:{}", s.0),
                MetricsScope::Agent(a) => format!("agent:{}", a.0),
                MetricsScope::Host => "host".into(),
            };
            (
                "metrics",
                json!({
                    "scope": scope,
                    "cpu_ms": x.cpu_ms,
                    "rss_bytes": x.rss_bytes,
                    "io_read_bytes": x.io_read_bytes,
                    "io_write_bytes": x.io_write_bytes,
                    "procs": x.procs,
                }),
                format!(
                    "scope={scope} cpu_ms={} rss={} procs={}",
                    x.cpu_ms,
                    format::bytes_str(x.rss_bytes),
                    x.procs
                ),
            )
        }
        _ => return None,
    })
}

fn cmd_watch(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("watch", args, &["json", "metrics"], &["seconds"])?;
    p.exact("watch", 0)?;
    let secs: Option<f64> = p.num("seconds")?;
    if secs.is_some_and(|s| !s.is_finite() || s < 0.0) {
        return Err(CliError::usage("--seconds must be a non-negative number"));
    }
    let deadline = secs.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let json_out = p.flag("json");
    let c = Client::connect(host, "menel-cli")?;
    // The host replays the open attention items and the agents right after `Hello`.
    loop {
        let left = match deadline {
            Some(d) => {
                let l = d.saturating_duration_since(Instant::now());
                if l.is_zero() {
                    return Ok(());
                }
                l
            }
            None => Duration::from_secs(3600),
        };
        match c.recv(left) {
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg((_, m)) => {
                let now = now_ms();
                if let Some((ev, mut obj, human)) = event_of(&m, p.flag("metrics"), now) {
                    let line = if json_out {
                        obj["ts_ms"] = json!(now);
                        obj["event"] = json!(ev);
                        format!("{obj}\n")
                    } else {
                        format!("{} {ev} {human}\n", format::hms(now))
                    };
                    put(io.out, &line)?;
                }
            }
            Recv::Timeout => {}
            Recv::Closed => {
                let _ = writeln!(io.err, "menel-cli: host closed the connection");
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_options_and_rest() {
        let p = parse(
            "spawn",
            &s(&["--name", "a", "--cols=90", "--", "sh", "-c", "x"]),
            &[],
            &["name", "cols"],
        )
        .unwrap();
        assert_eq!(p.opt("name"), Some("a"));
        assert_eq!(p.num::<u16>("cols").unwrap(), Some(90));
        assert_eq!(p.rest, s(&["sh", "-c", "x"]));
        assert!(parse("ls", &s(&["--nope"]), &[], &[]).is_err());
        assert!(parse("dump", &s(&["--seconds"]), &[], &["seconds"]).is_err());
    }

    #[test]
    fn spawn_answer_matches_name_parent_and_project() {
        let spec = SessionSpec {
            name: "a".into(),
            kind: SessionKind::Native,
            program: "sh".into(),
            args: vec![],
            cwd: None,
            env: vec![],
            size: Size { cols: 80, rows: 24 },
            group: Some(" web ".into()),
            parent: None,
            declared: false,
            color: None,
        };
        let info = SessionInfo {
            id: SessionId(1),
            name: "a".into(),
            kind: SessionKind::Native,
            state: SessionState::Running,
            size: spec.size,
            created_ms: 0,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: Some("web".into()),
            parent: None,
            declared: false,
            color: None,
        };
        assert!(answers(&info, &spec));
        let other = |f: fn(&mut SessionInfo)| {
            let mut i = info.clone();
            f(&mut i);
            answers(&i, &spec)
        };
        assert!(!other(|i| i.name = "b".into()));
        assert!(!other(|i| i.group = None));
        assert!(!other(|i| i.parent = Some(SessionId(9))));
        let child = SessionSpec {
            group: None,
            parent: Some(SessionId(9)),
            ..spec
        };
        let inherited = SessionInfo {
            parent: Some(SessionId(9)),
            ..info
        };
        assert!(answers(&inherited, &child));
    }

    #[test]
    fn git_arguments() {
        assert!(parse("git", &s(&["7", "--json"]), &["json"], &[]).is_ok());
        let p = parse("git", &s(&[]), &["json"], &[]).unwrap();
        assert!(p.exact("git", 1).is_err());
        assert!(session_id("x").is_err());
        assert!(parse("git", &s(&["7", "--nope"]), &["json"], &[]).is_err());
    }

    #[test]
    fn watch_formats_bell_and_rename() {
        let session = menel_ipc::msg::SessionId(7);
        let (name, json, text) = event_of(&HostMsg::Bell { session }, false, 0).unwrap();
        assert_eq!(name, "bell");
        assert_eq!(json["session"], 7);
        assert_eq!(text, "session=7");
        let renamed = HostMsg::SessionRenamed {
            session,
            name: "n".into(),
        };
        let (name, _, text) = event_of(&renamed, false, 0).unwrap();
        assert_eq!(name, "session_renamed");
        assert_eq!(text, "session=7 name=n");
        let cwd = HostMsg::SessionCwd {
            session,
            cwd: "/tmp/a b".into(),
        };
        let (name, json, text) = event_of(&cwd, false, 0).unwrap();
        assert_eq!(name, "session_cwd");
        assert_eq!(json["cwd"], "/tmp/a b");
        assert_eq!(text, "session=7 cwd=/tmp/a b");
    }
}
