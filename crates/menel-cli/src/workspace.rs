//! Workspace commands: `up`, `down` and `status` over a `menel.toml`.

use std::path::Path;
use std::time::{Duration, Instant};

use menel_client::{HostLaunch, ensure_host};
use menel_ipc::msg::{ClientMsg, HostMsg, SessionId, SessionInfo, SessionSpec};
use menel_workspace::{Action, DeclaredSession, Workspace, default_shell_for, plan};
use serde_json::{Value, json};

use crate::client::{CliError, Client, ClientError, Recv};
use crate::commands::{AgentTable, Io, parse, put};
use crate::format::{self, is_active, state_str};

/// A loaded workspace and its sessions resolved for this operating system.
struct Loaded {
    ws: Workspace,
    declared: Vec<DeclaredSession>,
}

/// Loads the `menel.toml` named by the optional positional argument (default `.`); warnings go
/// to stderr, any failure is a usage error (exit 2).
fn load(pos: &[String], io: &mut Io) -> Result<Loaded, CliError> {
    let path = pos.first().map_or(".", String::as_str);
    let file = Workspace::find(Path::new(path)).map_err(|e| CliError::usage(e.to_string()))?;
    let (ws, warnings) = Workspace::load(&file).map_err(|e| CliError::usage(e.to_string()))?;
    for w in warnings {
        let _ = std::io::Write::write_all(io.err, format!("menel-cli: warning: {w}\n").as_bytes());
    }
    let os = std::env::consts::OS;
    let shell = default_shell_for(os, std::env::var("SHELL").ok().as_deref());
    let declared = ws.sessions(os, &shell);
    Ok(Loaded { ws, declared })
}

fn at_most_one(cmd: &str, p: &crate::commands::Parsed) -> Result<(), CliError> {
    if p.pos.len() > 1 {
        return Err(CliError::usage(format!(
            "`{cmd}` takes at most one PATH; see `menel-cli {cmd} --help`"
        )));
    }
    Ok(())
}

/// Sends `Spawn` and waits for its `SessionCreated`; `Ok(Err(msg))` is a refusal by the host.
fn spawn_and_wait(
    c: &mut Client,
    spec: &SessionSpec,
) -> Result<Result<SessionInfo, String>, CliError> {
    c.send(ClientMsg::Spawn(spec.clone()))?;
    loop {
        match c.recv(Duration::from_secs(30)) {
            Recv::Msg((_, HostMsg::SessionCreated(info))) if info.name == spec.name => {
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

pub(crate) fn cmd_up(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("up", args, &["json"], &[])?;
    at_most_one("up", &p)?;
    let l = load(&p.pos, io)?;
    let launch = HostLaunch::default_for(host)?;
    let (mut c, started) = ensure_host(host, "menel-cli", &launch, Duration::from_secs(5))?;
    let (existing, _) = c.list()?;
    // (name, action, id, error)
    let mut rows: Vec<(String, String, Option<u64>, Option<String>)> = Vec::new();
    for item in plan(&l.declared, &existing) {
        match item.action {
            Action::Running(id) => rows.push((item.full_name, "running".into(), Some(id.0), None)),
            Action::Spawn(spec) => match spawn_and_wait(&mut c, &spec)? {
                Ok(info) => rows.push((item.full_name, "started".into(), Some(info.id.0), None)),
                Err(m) => rows.push((item.full_name, format!("failed: {m}"), None, Some(m))),
            },
        }
    }
    let failed = rows.iter().any(|r| r.3.is_some());
    if p.flag("json") {
        let sessions: Vec<Value> = rows
            .iter()
            .map(|(n, a, id, e)| {
                let action = if e.is_some() { "failed" } else { a.as_str() };
                json!({"name": n, "action": action, "id": id, "error": e})
            })
            .collect();
        put(
            io.out,
            &format!(
                "{}\n",
                json!({"host_started": started, "sessions": sessions})
            ),
        )?;
    } else {
        if started {
            put(io.out, &format!("host started (pid {})\n", c.host_pid))?;
        }
        let table: Vec<Vec<String>> = rows
            .iter()
            .map(|(n, a, id, _)| {
                vec![
                    n.clone(),
                    a.clone(),
                    id.map_or("-".into(), |i| i.to_string()),
                ]
            })
            .collect();
        put(
            io.out,
            &format::render_table(&["SESSION", "ACTION", "ID"], &table),
        )?;
    }
    if failed {
        // Details were printed above; an empty message keeps stderr quiet.
        return Err(CliError::error(""));
    }
    Ok(())
}

/// Sessions of the host that belong to the workspace (name starts with `<workspace>/`).
fn of_workspace<'a>(ws: &Workspace, all: &'a [SessionInfo]) -> Vec<&'a SessionInfo> {
    let prefix = format!("{}/", ws.name);
    let mut v: Vec<&SessionInfo> = all.iter().filter(|s| s.name.starts_with(&prefix)).collect();
    v.sort_by_key(|s| s.id);
    v
}

pub(crate) fn cmd_down(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("down", args, &["forget", "json"], &[])?;
    at_most_one("down", &p)?;
    let l = load(&p.pos, io)?;
    let mut c = Client::connect(host, "menel-cli")?;
    let (all, _) = c.list()?;
    let mine = of_workspace(&l.ws, &all);
    let active: Vec<SessionId> = mine
        .iter()
        .filter(|s| is_active(&s.state))
        .map(|s| s.id)
        .collect();
    for id in &active {
        c.send(ClientMsg::Kill { session: *id })?;
    }
    // Wait until the killed sessions are no longer active (up to 5 s).
    let mut now = all.clone();
    let deadline = Instant::now() + Duration::from_secs(5);
    if !active.is_empty() {
        loop {
            now = c.list()?.0;
            let still = now
                .iter()
                .any(|s| active.contains(&s.id) && is_active(&s.state));
            if !still || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    // (name, id, result)
    let mut rows: Vec<(String, u64, String)> = Vec::new();
    let mut failed = false;
    let mut to_forget = Vec::new();
    for s in of_workspace(&l.ws, &now) {
        let was_active = active.contains(&s.id);
        let result = if is_active(&s.state) {
            failed = true;
            "still running".to_string()
        } else if p.flag("forget") {
            to_forget.push(s.id);
            if was_active {
                "killed, forgotten"
            } else {
                "forgotten"
            }
            .to_string()
        } else if was_active {
            "killed".to_string()
        } else {
            continue;
        };
        rows.push((s.name.clone(), s.id.0, result));
    }
    for id in &to_forget {
        c.send(ClientMsg::Forget { session: *id })?;
    }
    if !to_forget.is_empty() {
        c.list()?; // barrier: reports a refused Forget as an error
    }
    if p.flag("json") {
        let v: Vec<Value> = rows
            .iter()
            .map(|(n, id, r)| json!({"name": n, "id": id, "result": r}))
            .collect();
        put(io.out, &format!("{}\n", json!({"sessions": v})))?;
    } else {
        let t: Vec<Vec<String>> = rows
            .iter()
            .map(|(n, _, r)| vec![n.clone(), r.clone()])
            .collect();
        put(io.out, &format::render_table(&["SESSION", "RESULT"], &t))?;
    }
    if failed {
        return Err(CliError::error(""));
    }
    Ok(())
}

pub(crate) fn cmd_status(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("status", args, &["json"], &[])?;
    at_most_one("status", &p)?;
    let l = load(&p.pos, io)?;
    let mut agents = AgentTable::default();
    let all = match Client::connect(host, "menel-cli") {
        Ok(mut c) => {
            let (all, side) = c.list()?;
            for (_, m) in &side {
                agents.apply(m);
            }
            // The host pushes the agents right after `Hello`; give it a moment.
            let deadline = Instant::now() + Duration::from_millis(150);
            while !agents.seen_snapshot {
                let left = deadline.saturating_duration_since(Instant::now());
                match c.recv(left) {
                    Recv::Msg((_, m)) => {
                        agents.apply(&m);
                    }
                    Recv::Timeout | Recv::Closed => break,
                }
            }
            all
        }
        Err(ClientError::NoHost(_)) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let mine = of_workspace(&l.ws, &all);
    // The live session of a name, else the newest one.
    let pick = |name: &str| -> Option<&SessionInfo> {
        let same = mine.iter().filter(|s| s.name == name);
        same.clone()
            .find(|s| is_active(&s.state))
            .or_else(|| same.max_by_key(|s| s.id))
            .copied()
    };
    // (name, declared, session)
    let mut rows: Vec<(String, bool, Option<&SessionInfo>)> = l
        .declared
        .iter()
        .map(|d| (d.full_name.clone(), true, pick(&d.full_name)))
        .collect();
    for s in &mine {
        if !l.declared.iter().any(|d| d.full_name == s.name) {
            rows.push((s.name.clone(), false, Some(s)));
        }
    }
    let agent_of = |s: Option<&SessionInfo>| -> String {
        let Some(s) = s else { return "-".into() };
        let v: Vec<String> = agents
            .agents
            .values()
            .filter(|a| a.session == s.id)
            .map(|a| format!("{}:{}", a.kind.0, format::agent_state_str(a.state)))
            .collect();
        if v.is_empty() {
            "-".into()
        } else {
            v.join(",")
        }
    };
    if p.flag("json") {
        let v: Vec<Value> = rows
            .iter()
            .map(|(n, declared, s)| {
                json!({
                    "name": n,
                    "declared": declared,
                    "state": s.map_or("not running".to_string(), |s| state_str(&s.state)),
                    "id": s.map(|s| s.id.0),
                    "agent": agent_of(*s),
                })
            })
            .collect();
        return put(
            io.out,
            &format!("{}\n", json!({"workspace": l.ws.name, "sessions": v})),
        );
    }
    let t: Vec<Vec<String>> = rows
        .iter()
        .map(|(n, declared, s)| {
            vec![
                if *declared {
                    n.clone()
                } else {
                    format!("{n} (undeclared)")
                },
                s.map_or("not running".to_string(), |s| state_str(&s.state)),
                s.map_or("-".into(), |s| s.id.0.to_string()),
                agent_of(*s),
            ]
        })
        .collect();
    put(
        io.out,
        &format::render_table(&["SESSION", "STATE", "ID", "AGENT"], &t),
    )
}
