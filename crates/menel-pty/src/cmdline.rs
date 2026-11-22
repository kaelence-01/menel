//! Pure helpers that build Windows process-creation inputs (command line and environment block).
//!
//! They are platform independent so they can be unit-tested everywhere.

/// Appends `arg` to `out` quoted according to the `CommandLineToArgvW` / MSVCRT rules.
pub fn append_arg(out: &mut Vec<u16>, arg: &str) {
    let needs_quotes = arg.is_empty()
        || arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"'));
    if !needs_quotes {
        out.extend(arg.encode_utf16());
        return;
    }
    out.push(u16::from(b'"'));
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else {
            if c == '"' {
                // Double the preceding backslashes and escape the quote itself.
                out.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes + 1));
            }
            backslashes = 0;
        }
        let mut buf = [0u16; 2];
        out.extend_from_slice(c.encode_utf16(&mut buf));
    }
    // Backslashes before the closing quote must be doubled.
    out.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes));
    out.push(u16::from(b'"'));
}

/// Builds the NUL-terminated UTF-16 command line for `program` and `args`.
pub fn command_line(program: &str, args: &[String]) -> Vec<u16> {
    let mut out = Vec::new();
    append_arg(&mut out, program);
    for a in args {
        out.push(u16::from(b' '));
        append_arg(&mut out, a);
    }
    out.push(0);
    out
}

/// Builds a `CREATE_UNICODE_ENVIRONMENT` block: `base` overridden by `extra` (names compared
/// case-insensitively, as Windows does), sorted case-insensitively, each entry NUL-terminated and
/// the block terminated by an extra NUL.
pub fn env_block(
    base: impl IntoIterator<Item = (String, String)>,
    extra: &[(String, String)],
) -> Vec<u16> {
    let mut vars: Vec<(String, String)> = Vec::new();
    for (k, v) in base.into_iter().chain(extra.iter().cloned()) {
        match vars.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&k)) {
            Some(slot) => *slot = (k, v),
            None => vars.push((k, v)),
        }
    }
    vars.sort_by_key(|(k, _)| k.to_ascii_uppercase());
    let mut out = Vec::new();
    for (k, v) in vars {
        out.extend(k.encode_utf16());
        out.push(u16::from(b'='));
        out.extend(v.encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cl(program: &str, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let v = command_line(program, &args);
        assert_eq!(v.last(), Some(&0));
        String::from_utf16(&v[..v.len() - 1]).unwrap()
    }

    #[test]
    fn plain_args_are_not_quoted() {
        assert_eq!(cl("cmd.exe", &["/c", "echo", "hi"]), "cmd.exe /c echo hi");
    }

    #[test]
    fn spaces_and_empty_are_quoted() {
        assert_eq!(cl("a b.exe", &["x y", ""]), r#""a b.exe" "x y" """#);
    }

    #[test]
    fn embedded_quotes_are_escaped() {
        assert_eq!(cl("p", &[r#"say "hi""#]), r#"p "say \"hi\"""#);
    }

    #[test]
    fn trailing_backslashes_are_doubled_inside_quotes() {
        assert_eq!(cl("p", &[r"C:\my dir\"]), r#"p "C:\my dir\\""#);
        assert_eq!(cl("p", &[r"C:\dir\"]), r"p C:\dir\");
    }

    #[test]
    fn backslashes_before_quote_are_doubled() {
        assert_eq!(cl("p", &[r#"a\"b"#]), r#"p "a\\\"b""#);
    }

    #[test]
    fn non_bmp_is_preserved() {
        assert_eq!(cl("p", &["🦀 x"]), "p \"🦀 x\"");
    }

    #[test]
    fn env_block_overrides_sorts_and_terminates() {
        let base = vec![
            ("b".to_string(), "1".to_string()),
            ("A".to_string(), "2".to_string()),
        ];
        let extra = vec![("B".to_string(), "9".to_string())];
        let v = env_block(base, &extra);
        let s: String = v
            .iter()
            .map(|&u| {
                if u == 0 {
                    '|'
                } else {
                    char::from_u32(u32::from(u)).unwrap()
                }
            })
            .collect();
        assert_eq!(s, "A=2|B=9||");
    }

    #[test]
    fn empty_env_block_is_double_nul() {
        assert_eq!(env_block(Vec::new(), &[]), vec![0, 0]);
    }
}
