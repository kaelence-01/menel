use std::fmt;

use crate::CURRENT;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Accepts "0.2.0" and "v0.2.0"; anything else (pre-release suffixes, missing parts) is None.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.');
        let mut next = || {
            let p = parts.next()?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse::<u32>().ok()
        };
        let v = Version {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        parts.next().is_none().then_some(v)
    }

    pub fn current() -> Version {
        Version::parse(CURRENT).expect("the workspace version is MAJOR.MINOR.PATCH")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_with_and_without_v() {
        let v = Version {
            major: 0,
            minor: 2,
            patch: 0,
        };
        assert_eq!(Version::parse("0.2.0"), Some(v));
        assert_eq!(Version::parse("v0.2.0"), Some(v));
    }

    #[test]
    fn rejects_malformed() {
        for s in ["1.2", "1.2.3-rc1", "x.y.z", "", "1.2.3.4", "1..3", "+1.2.3"] {
            assert_eq!(Version::parse(s), None, "{s}");
        }
    }

    #[test]
    fn orders_numerically() {
        assert!(Version::parse("0.10.0") > Version::parse("0.9.9"));
        assert!(Version::parse("1.0.0") > Version::parse("0.99.99"));
    }

    #[test]
    fn displays_without_v() {
        assert_eq!(Version::parse("v1.20.3").unwrap().to_string(), "1.20.3");
    }

    #[test]
    fn current_parses() {
        assert_eq!(Version::current().to_string(), CURRENT);
    }
}
