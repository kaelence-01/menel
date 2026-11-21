//! Pure process classification: assigns each relevant process to one attribution category.

use std::collections::{HashMap, HashSet};

/// A process as seen in the OS process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcInfo {
    /// Process id.
    pub pid: u32,
    /// Parent process id.
    pub ppid: u32,
    /// Executable name (with or without `.exe`).
    pub name: String,
}

/// Attribution category of a sampled process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// The terminal under test and its helper processes.
    Terminal,
    /// `conhost` / `OpenConsole` created for the pseudoconsole.
    PtyLayer,
    /// WSL plumbing (`wsl`, `wslhost`, `vmmemWSL`, ...).
    Environment,
    /// Interactive shells.
    Shell,
    /// Anything launched inside a shell (agents and their descendants).
    Agent,
}

impl Category {
    /// All categories, in report order.
    pub const ALL: [Category; 5] = [
        Category::Terminal,
        Category::PtyLayer,
        Category::Environment,
        Category::Shell,
        Category::Agent,
    ];

    /// Stable lowercase label used in the CSV and the summary.
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Terminal => "terminal",
            Category::PtyLayer => "pty-layer",
            Category::Environment => "environment",
            Category::Shell => "shell",
            Category::Agent => "agent",
        }
    }
}

const PTY_NAMES: &[&str] = &["conhost", "openconsole"];
const ENV_NAMES: &[&str] = &[
    "wsl",
    "wslhost",
    "wslservice",
    "wslrelay",
    "vmmemwsl",
    "vmmem",
];
const SHELL_NAMES: &[&str] = &[
    "pwsh",
    "powershell",
    "cmd",
    "bash",
    "zsh",
    "fish",
    "sh",
    "nu",
];

/// Lowercases a name and strips a trailing `.exe`.
fn normalize(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => lower,
    }
}

fn own_category(norm: &str, terminals: &HashSet<String>) -> Option<Category> {
    if terminals.contains(norm) {
        Some(Category::Terminal)
    } else if PTY_NAMES.contains(&norm) {
        Some(Category::PtyLayer)
    } else if ENV_NAMES.contains(&norm) {
        Some(Category::Environment)
    } else if SHELL_NAMES.contains(&norm) {
        Some(Category::Shell)
    } else {
        None
    }
}

/// Returns the relevant processes with their category.
///
/// Relevant = every terminal process and its descendants, plus every environment process.
/// A process is categorised by its own name first, otherwise by its nearest classified ancestor
/// (terminal -> terminal, pty-layer -> pty-layer, shell/agent -> agent, environment -> environment).
pub fn classify(procs: &[ProcInfo], terminal_names: &[String]) -> Vec<(ProcInfo, Category)> {
    let terminals: HashSet<String> = terminal_names.iter().map(|n| normalize(n)).collect();
    let by_pid: HashMap<u32, &ProcInfo> = procs.iter().map(|p| (p.pid, p)).collect();

    let mut out = Vec::new();
    for p in procs {
        let own = own_category(&normalize(&p.name), &terminals);
        if let Some(cat) = own
            && (cat == Category::Terminal || cat == Category::Environment)
        {
            out.push((p.clone(), cat));
            continue;
        }
        // Walk ancestors until a terminal ancestor (relevant) or an inheritable category is found.
        let mut visited = HashSet::new();
        visited.insert(p.pid);
        let mut inherited: Option<Category> = None;
        let mut under_terminal = false;
        let mut cur = p.ppid;
        while let Some(parent) = by_pid.get(&cur) {
            if !visited.insert(parent.pid) {
                break;
            }
            let pcat = own_category(&normalize(&parent.name), &terminals);
            if inherited.is_none() {
                inherited = match pcat {
                    Some(Category::Terminal) => Some(Category::Terminal),
                    Some(Category::PtyLayer) => Some(Category::PtyLayer),
                    Some(Category::Shell) | Some(Category::Agent) => Some(Category::Agent),
                    Some(Category::Environment) => Some(Category::Environment),
                    None => None,
                };
            }
            if pcat == Some(Category::Terminal) {
                under_terminal = true;
                break;
            }
            cur = parent.ppid;
        }
        if !under_terminal {
            continue;
        }
        if let Some(cat) = own.or(inherited) {
            out.push((p.clone(), cat));
        } else {
            // Under a terminal but no classified ancestor nearer than the terminal itself is
            // impossible (the terminal is classified), so `inherited` is always set here.
            out.push((p.clone(), Category::Terminal));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, name: &str) -> ProcInfo {
        ProcInfo {
            pid,
            ppid,
            name: name.to_string(),
        }
    }

    fn table() -> Vec<ProcInfo> {
        vec![
            p(1, 0, "System"),
            p(10, 1, "WindowsTerminal.exe"),
            p(11, 10, "OpenConsole.exe"),
            p(12, 11, "pwsh.exe"),
            p(13, 12, "node.exe"),
            p(14, 13, "git.exe"),
            p(15, 10, "msedgewebview2.exe"),
            p(20, 1, "chrome.exe"),
            p(21, 20, "chrome.exe"),
            p(30, 0, "vmmemWSL"),
        ]
    }

    fn cats(res: &[(ProcInfo, Category)]) -> HashMap<u32, Category> {
        res.iter().map(|(p, c)| (p.pid, *c)).collect()
    }

    #[test]
    fn classifies_chain() {
        let res = classify(&table(), &["WindowsTerminal.exe".to_string()]);
        let m = cats(&res);
        assert_eq!(m[&10], Category::Terminal);
        assert_eq!(m[&11], Category::PtyLayer);
        assert_eq!(m[&12], Category::Shell);
        assert_eq!(m[&13], Category::Agent);
        assert_eq!(m[&14], Category::Agent);
        assert_eq!(m[&15], Category::Terminal);
        assert_eq!(m[&30], Category::Environment);
        assert_eq!(m.len(), 7);
    }

    #[test]
    fn unrelated_excluded() {
        let res = classify(&table(), &["WindowsTerminal.exe".to_string()]);
        let m = cats(&res);
        assert!(!m.contains_key(&20) && !m.contains_key(&21) && !m.contains_key(&1));
    }

    #[test]
    fn case_and_exe_insensitive() {
        let res = classify(&table(), &["windowsterminal".to_string()]);
        assert_eq!(cats(&res)[&10], Category::Terminal);
        let procs = vec![p(1, 0, "WARP.EXE"), p(2, 1, "BASH")];
        let res = classify(&procs, &["warp.exe".to_string()]);
        let m = cats(&res);
        assert_eq!(m[&1], Category::Terminal);
        assert_eq!(m[&2], Category::Shell);
    }

    #[test]
    fn no_terminal_keeps_environment_only() {
        let res = classify(&table(), &["nothing.exe".to_string()]);
        let m = cats(&res);
        assert_eq!(m.len(), 1);
        assert_eq!(m[&30], Category::Environment);
    }

    #[test]
    fn environment_child_inherits() {
        let procs = vec![
            p(1, 0, "Code.exe"),
            p(2, 1, "wsl.exe"),
            p(3, 2, "helper.exe"),
        ];
        let res = classify(&procs, &["Code.exe".to_string()]);
        let m = cats(&res);
        assert_eq!(m[&2], Category::Environment);
        assert_eq!(m[&3], Category::Environment);
    }

    #[test]
    fn cycle_terminates() {
        let procs = vec![
            p(1, 2, "a.exe"),
            p(2, 1, "b.exe"),
            p(3, 3, "WindowsTerminal.exe"),
            p(4, 4, "c.exe"),
        ];
        let res = classify(&procs, &["WindowsTerminal.exe".to_string()]);
        let m = cats(&res);
        assert_eq!(m.len(), 1);
        assert_eq!(m[&3], Category::Terminal);
    }

    #[test]
    fn as_str_labels() {
        let labels: Vec<&str> = Category::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(
            labels,
            ["terminal", "pty-layer", "environment", "shell", "agent"]
        );
    }
}
