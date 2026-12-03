//! Keeps view code on the design system (ADR-0009): no raw colours or sizes outside `theme.rs`.

use std::fs;
use std::path::{Path, PathBuf};

// Screens not yet moved to `ui` components and tokens (paths relative to `src/view`). This list
// may only shrink: wave 2 of the UI work empties it.
const LEGACY: &[&str] = &[
    "mod.rs",
    "sidebar.rs",
    "right.rs",
    "panes.rs",
    "palette.rs",
    "search.rs",
    "geometry.rs",
];

/// Files that define or exercise the rules rather than follow them.
const EXEMPT_NAMES: &[&str] = &["theme.rs", "tests.rs", "lint.rs"];

/// The rule each line of `source` breaks, as `(1-based line, reason)`.
fn violations(source: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for (i, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        let reason = if code.contains("Rgba::hex(") || has_rgba_literal(code) {
            Some("raw colour")
        } else if has_numeric_px(code) {
            Some("numeric literal passed to px(")
        } else if code.contains("Style::ui(")
            || code.contains("Style::mono(")
            || code.contains(".bold()")
        {
            Some("legacy text style")
        } else {
            None
        };
        if let Some(reason) = reason {
            found.push((i + 1, reason));
        }
    }
    found
}

/// `Rgba {` that builds a value, not a return type or an impl header.
fn has_rgba_literal(code: &str) -> bool {
    code.match_indices("Rgba {").any(|(at, _)| {
        let before = code[..at].trim_end();
        !(before.ends_with("->") || before.ends_with("impl") || before.ends_with("for"))
    })
}

fn has_numeric_px(code: &str) -> bool {
    code.match_indices("px(").any(|(at, _)| {
        let before = code[..at].chars().next_back();
        let standalone = !before.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let next = code[at + 3..].trim_start().chars().next();
        standalone && next.is_some_and(|c| c.is_ascii_digit())
    })
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read view dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn view_code_uses_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/view");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    assert!(!files.is_empty());

    let mut report = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&root)
            .expect("under view")
            .to_string_lossy()
            .replace('\\', "/");
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if EXEMPT_NAMES.contains(&name) || LEGACY.contains(&rel.as_str()) {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        for (line, reason) in violations(&source) {
            report.push(format!("{rel}:{line}: {reason}"));
        }
    }
    assert!(
        report.is_empty(),
        "view code must use theme tokens and ui components:\n{}",
        report.join("\n")
    );
}

#[test]
fn scanner_flags_bad_lines_and_accepts_tokens() {
    let bad = [
        "let c = Rgba::hex(0x123456);",
        "let c = Rgba { r: 1, g: 2, b: 3, a: 4 };",
        "let c = Rgba {",
        "let w = c.px(12.0);",
        "let w = px( 3.0, s);",
        "let s = Style::ui(STAR, 12.0);",
        "let s = Style::mono(STAR, 12.0);",
        "let s = text::BODY.bold();",
    ];
    for line in bad {
        assert_eq!(violations(line).len(), 1, "{line}");
    }
    let good = [
        "let w = c.px(size::BORDER);",
        "let h = c.px(space::L) * 2.0;",
        "// Rgba::hex(0x1) in a comment",
        "pub(crate) fn px(v: f32, scale: f32) -> f32 {",
        "fn transparent() -> Rgba {",
        "pub(crate) fn ui(color: Rgba, size: f32) -> Self {",
    ];
    for line in good {
        assert!(violations(line).is_empty(), "{line}");
    }
    assert_eq!(
        violations("ok\nlet c = Rgba::hex(1);\n"),
        [(2, "raw colour")]
    );
}
