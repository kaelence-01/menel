//! URL detection in plain text, for [`crate::TerminalEngine::link_at`].

/// The `http://` and `https://` URLs in `text`, oldest first, as inclusive `(first, last)`
/// indices into `text`. The scheme is matched without regard to case and must not follow a
/// letter or digit (`xhttp://a` is not a URL). A URL needs at least one character after `//`.
/// Where a URL ends is described on [`crate::TerminalEngine::link_at`].
pub(crate) fn find_urls(text: &[char]) -> Vec<(usize, usize)> {
    let mut urls = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let follows_alnum = i > 0 && text[i - 1].is_ascii_alphanumeric();
        match scheme_len(&text[i..]) {
            Some(scheme) if !follows_alnum => {
                let body = i + scheme;
                match url_end(text, body) {
                    Some(last) => {
                        urls.push((i, last));
                        i = last + 1;
                    }
                    None => i = body,
                }
            }
            _ => i += 1,
        }
    }
    urls
}

/// Length of a leading `http://` or `https://`, if any.
fn scheme_len(text: &[char]) -> Option<usize> {
    let lower = |k: usize| text.get(k).map(|c| c.to_ascii_lowercase());
    let head: String = (0..4).filter_map(lower).collect();
    if head != "http" {
        return None;
    }
    let secure = usize::from(lower(4) == Some('s'));
    let colon = 4 + secure;
    (lower(colon) == Some(':') && lower(colon + 1) == Some('/') && lower(colon + 2) == Some('/'))
        .then_some(colon + 3)
}

/// Index of the last char of the URL whose text after `//` starts at `body`, or `None` when
/// nothing is left once trailing punctuation is trimmed.
fn url_end(text: &[char], body: usize) -> Option<usize> {
    let stop = |c: char| c.is_whitespace() || c.is_control() || "<>\"'`".contains(c);
    let mut end = body;
    while end < text.len() && !stop(text[end]) {
        end += 1;
    }
    while end > body {
        let last = text[end - 1];
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' | ']' | '}' => {
                let opener = match last {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                let url = &text[body..end];
                let count = |ch: char| url.iter().filter(|&&c| c == ch).count();
                count(last) > count(opener)
            }
            _ => false,
        };
        if !trim {
            break;
        }
        end -= 1;
    }
    (end > body).then(|| end - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(s: &str) -> Vec<String> {
        let text: Vec<char> = s.chars().collect();
        find_urls(&text)
            .into_iter()
            .map(|(a, b)| text[a..=b].iter().collect())
            .collect()
    }

    #[test]
    fn finds_http_and_https() {
        assert_eq!(urls("see http://a.io/x now"), ["http://a.io/x"]);
        assert_eq!(urls("see https://a.io/x now"), ["https://a.io/x"]);
    }

    #[test]
    fn scheme_is_case_insensitive() {
        assert_eq!(urls("HTTPS://A.IO/X"), ["HTTPS://A.IO/X"]);
        assert_eq!(urls("Http://a.io"), ["Http://a.io"]);
    }

    #[test]
    fn scheme_must_not_follow_alphanumeric() {
        assert!(urls("xhttp://a.io").is_empty());
        assert!(urls("9https://a.io").is_empty());
        assert_eq!(urls("-https://a.io"), ["https://a.io"]);
    }

    #[test]
    fn other_schemes_and_bare_scheme_are_not_urls() {
        assert!(urls("ftp://a.io").is_empty());
        assert!(urls("http:/a.io").is_empty());
        assert!(urls("http://").is_empty());
        assert!(urls("http:// x").is_empty());
    }

    #[test]
    fn ends_before_whitespace_control_and_delimiters() {
        assert_eq!(urls("https://a.io/x y"), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x\ty"), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x\u{1b}[0m"), ["https://a.io/x"]);
        for d in ['<', '>', '"', '\'', '`'] {
            assert_eq!(urls(&format!("{d}https://a.io/x{d}")), ["https://a.io/x"]);
        }
    }

    #[test]
    fn trailing_punctuation_is_trimmed() {
        assert_eq!(urls("https://a.io/x."), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x,"), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x;:"), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x!?"), ["https://a.io/x"]);
        assert_eq!(urls("https://a.io/x?q=1."), ["https://a.io/x?q=1"]);
        assert_eq!(urls("https://a.io/x.?!,"), ["https://a.io/x"]);
    }

    #[test]
    fn unmatched_closing_brackets_are_trimmed() {
        assert_eq!(urls("(see https://a.io/x)."), ["https://a.io/x"]);
        assert_eq!(urls("[https://a.io/x]"), ["https://a.io/x"]);
        assert_eq!(urls("{https://a.io/x}"), ["https://a.io/x"]);
        assert_eq!(urls("(https://a.io/x),"), ["https://a.io/x"]);
    }

    #[test]
    fn matched_closing_brackets_are_kept() {
        assert_eq!(
            urls("https://en.wikipedia.org/wiki/Rust_(lenguaje)"),
            ["https://en.wikipedia.org/wiki/Rust_(lenguaje)"]
        );
        assert_eq!(
            urls("(https://en.wikipedia.org/wiki/Rust_(lenguaje))."),
            ["https://en.wikipedia.org/wiki/Rust_(lenguaje)"]
        );
        assert_eq!(urls("https://a.io/[x]"), ["https://a.io/[x]"]);
    }

    #[test]
    fn nothing_left_after_trimming_is_not_a_url() {
        assert!(urls("https://.").is_empty());
        assert!(urls("https://)").is_empty());
        assert!(urls("(https://?)").is_empty());
    }

    #[test]
    fn non_ascii_path_is_allowed() {
        assert_eq!(urls("https://a.io/niño/ü"), ["https://a.io/niño/ü"]);
    }

    #[test]
    fn two_urls_on_one_line_with_indices() {
        let text: Vec<char> = "a http://x.io b https://y.io/z".chars().collect();
        assert_eq!(find_urls(&text), [(2, 12), (16, 29)]);
    }

    #[test]
    fn adjacent_url_is_not_split_by_inner_scheme() {
        assert_eq!(
            urls("https://a.io/?u=http://b.io"),
            ["https://a.io/?u=http://b.io"]
        );
    }

    #[test]
    fn url_at_the_very_end() {
        let text: Vec<char> = "go https://a.io".chars().collect();
        assert_eq!(find_urls(&text), [(3, 14)]);
        assert_eq!(urls("https://a"), ["https://a"]);
    }

    #[test]
    fn empty_text() {
        assert!(find_urls(&[]).is_empty());
    }
}
