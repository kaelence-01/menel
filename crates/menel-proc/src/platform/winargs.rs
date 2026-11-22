//! Parser for Windows command lines (the `CommandLineToArgvW` / MSVCRT rules).

/// Splits a Windows command line into arguments.
///
/// Rules: whitespace separates arguments outside quotes; `2n` backslashes before a quote yield
/// `n` backslashes and toggle quoting; `2n+1` backslashes before a quote yield `n` backslashes
/// and a literal quote; backslashes elsewhere are literal. Inside quotes, `""` yields a literal
/// quote (MSVCRT 2008+ behaviour). The first argument (the program) is parsed with the simpler
/// rule that backslashes are never escapes.
pub(crate) fn parse(cmdline: &str) -> Vec<String> {
    let mut chars = cmdline.chars().peekable();
    let mut args = Vec::new();

    // Program name: quoted up to the next quote, or up to whitespace.
    while chars.next_if(|c| c.is_whitespace()).is_some() {}
    if chars.peek().is_none() {
        return args;
    }
    let mut prog = String::new();
    if chars.next_if_eq(&'"').is_some() {
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            prog.push(c);
        }
    } else {
        while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
            prog.push(c);
        }
    }
    args.push(prog);

    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.peek().is_none() {
            return args;
        }
        let mut arg = String::new();
        let mut in_quotes = false;
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() && !in_quotes {
                break;
            }
            chars.next();
            match c {
                '\\' => {
                    let mut n = 1;
                    while chars.next_if_eq(&'\\').is_some() {
                        n += 1;
                    }
                    if chars.peek() == Some(&'"') {
                        arg.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            chars.next();
                            arg.push('"');
                        }
                    } else {
                        arg.extend(std::iter::repeat_n('\\', n));
                    }
                }
                '"' => {
                    if in_quotes && chars.next_if_eq(&'"').is_some() {
                        arg.push('"');
                    } else {
                        in_quotes = !in_quotes;
                    }
                }
                _ => arg.push(c),
            }
        }
        args.push(arg);
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn plain_and_quoted() {
        assert_eq!(
            parse(r#"node.exe a  "b c" d"#),
            v(&["node.exe", "a", "b c", "d"])
        );
        assert_eq!(
            parse(r#""C:\Program Files\nodejs\node.exe" cli.js --x"#),
            v(&[r"C:\Program Files\nodejs\node.exe", "cli.js", "--x"])
        );
    }

    #[test]
    fn backslash_rules() {
        assert_eq!(parse(r#"p a\\b "c\\" d"#), v(&["p", r"a\\b", r"c\", "d"]));
        assert_eq!(parse(r#"p "a\"b""#), v(&["p", r#"a"b"#]));
        assert_eq!(parse(r#"p "x""y""#), v(&["p", r#"x"y"#]));
    }

    #[test]
    fn empty_and_whitespace() {
        assert!(parse("").is_empty());
        assert!(parse("   ").is_empty());
        assert_eq!(parse(r#"p """#), v(&["p", ""]));
    }
}
