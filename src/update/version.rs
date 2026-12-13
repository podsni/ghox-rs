//! Port of `internal/update/version.go`: semantic versions.

use std::cmp::Ordering;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Version {
    pub major: i64,
    pub minor: i64,
    pub patch: i64,
    pub pre: String,
}

static VERSION_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^v?([0-9]+)\.([0-9]+)\.([0-9]+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$",
    )
    .unwrap()
});

pub fn parse_version(v: &str) -> Result<Version, String> {
    let v = v.trim();
    let invalid = || format!("{}: {v}", super::ERR_INVALID_VERSION);
    let m = VERSION_RE.captures(v).ok_or_else(invalid)?;
    let num = |i: usize| m[i].parse::<i64>().map_err(|_| invalid());
    Ok(Version {
        major: num(1)?,
        minor: num(2)?,
        patch: num(3)?,
        pre: m.get(4).map(|x| x.as_str().to_string()).unwrap_or_default(),
    })
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

impl Version {
    pub fn compare(&self, o: &Version) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                _ if self.pre == o.pre => Ordering::Equal,
                _ => compare_prerelease(&self.pre, &o.pre),
            })
    }

    pub fn is_newer_than(&self, o: &Version) -> bool {
        self.compare(o) == Ordering::Greater
    }
}

/// Go's `strconv.Atoi` acceptance: optional sign, ASCII digits.
fn atoi(s: &str) -> Option<i64> {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let (as_, bs): (Vec<&str>, Vec<&str>) = (a.split('.').collect(), b.split('.').collect());
    for (x, y) in as_.iter().zip(&bs) {
        let o = match (atoi(x), atoi(y)) {
            (Some(an), Some(bn)) => an.cmp(&bn),
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            (None, None) => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    as_.len().cmp(&bs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_order() {
        let v = parse_version(" v1.2.3-rc.1+build ").unwrap();
        assert_eq!(v.to_string(), "1.2.3-rc.1");
        assert_eq!(
            parse_version("1.2").unwrap_err(),
            "invalid version format: 1.2"
        );
        let cmp = |a: &str, b: &str| {
            parse_version(a)
                .unwrap()
                .compare(&parse_version(b).unwrap())
        };
        assert_eq!(cmp("1.0.0", "1.0.0-rc.1"), Ordering::Greater);
        assert_eq!(cmp("1.0.0-alpha", "1.0.0-alpha.1"), Ordering::Less);
        assert_eq!(cmp("1.0.0-alpha.2", "1.0.0-alpha.10"), Ordering::Less);
        assert_eq!(cmp("1.0.0-1", "1.0.0-alpha"), Ordering::Less);
        assert_eq!(cmp("0.10.0", "0.9.9"), Ordering::Greater);
    }
}
