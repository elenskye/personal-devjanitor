//! End of support (OLD on the ENV page): the date each release line stops getting fixes upstream.
//! A version past its date is old (unless it is the default, see `env`); unknown versions never are.
//! Lines older than a table's first entry ended long ago and count as old.

use crate::sandbox::spec::parse_date;

/// Node.js majors (odd ones: six months after release).
const NODE: &[(u32, &str)] = &[
    (14, "2023-04-30"),
    (16, "2023-09-11"),
    (17, "2022-06-01"),
    (18, "2025-04-30"),
    (19, "2023-06-01"),
    (20, "2026-04-30"),
    (21, "2024-06-01"),
    (22, "2027-04-30"),
    (23, "2025-06-01"),
    (24, "2028-04-30"),
    (25, "2026-06-01"),
    (26, "2029-04-30"),
];

/// Python minors (3.x).
const PYTHON: &[(u32, &str)] = &[
    (7, "2023-06-27"),
    (8, "2024-10-07"),
    (9, "2025-10-31"),
    (10, "2026-10-31"),
    (11, "2027-10-31"),
    (12, "2028-10-31"),
    (13, "2029-10-31"),
    (14, "2030-10-31"),
];

/// Java majors: LTS lines as the open builds (Temurin) support them, the others until the next release.
const JAVA: &[(u32, &str)] = &[
    (8, "2030-12-31"),
    (9, "2018-03-20"),
    (10, "2018-09-25"),
    (11, "2027-10-31"),
    (12, "2019-09-17"),
    (13, "2020-03-17"),
    (14, "2020-09-15"),
    (15, "2021-03-16"),
    (16, "2021-09-14"),
    (17, "2029-10-31"),
    (18, "2022-09-20"),
    (19, "2023-03-21"),
    (20, "2023-09-19"),
    (21, "2029-12-31"),
    (22, "2024-09-17"),
    (23, "2025-03-18"),
    (24, "2025-09-16"),
    (25, "2031-09-30"),
    (26, "2026-09-15"),
    (27, "2027-03-16"),
];

/// .NET majors (Core 1–3 count as 1–3).
const DOTNET: &[(u32, &str)] = &[
    (3, "2022-12-13"),
    (5, "2022-05-10"),
    (6, "2024-11-12"),
    (7, "2024-05-14"),
    (8, "2026-11-10"),
    (9, "2026-11-10"),
    (10, "2028-11-14"),
    (11, "2028-11-14"),
];

/// Ruby minors (3.x).
const RUBY: &[(u32, &str)] =
    &[(0, "2024-04-23"), (1, "2025-03-26"), (2, "2026-03-31"), (3, "2027-03-31"), (4, "2028-03-31")];

/// PHP minors (8.x).
const PHP: &[(u32, &str)] =
    &[(0, "2023-11-26"), (1, "2025-12-31"), (2, "2026-12-31"), (3, "2027-12-31"), (4, "2028-12-31")];

fn nums(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).take(3).filter_map(|s| s.parse().ok()).collect()
}

/// `1.8.0_462` → 8, `25.0.1` → 25.
pub fn java_major(v: &str) -> Option<u32> {
    match nums(v).as_slice() {
        [1, m, ..] => Some(*m),
        [m, ..] => Some(*m),
        [] => None,
    }
}

/// Days since 1970 the line of `version` stops being supported; `None` = unknown (never old).
/// `Some(i64::MIN)` = older than the table (long gone).
pub fn end_of(tool: &str, version: &str) -> Option<i64> {
    let n = nums(version);
    let (table, key): (&[(u32, &str)], u32) = match tool {
        "node" => (NODE, *n.first()?),
        "python" if n.first() == Some(&3) => (PYTHON, *n.get(1)?),
        "python" if n.first() == Some(&2) => return Some(i64::MIN),
        "java" => (JAVA, java_major(version)?),
        "dotnet" => (DOTNET, *n.first()?),
        "ruby" if n.first() == Some(&3) => (RUBY, *n.get(1)?),
        "ruby" if n.first().is_some_and(|&m| m < 3) => return Some(i64::MIN),
        "php" if n.first() == Some(&8) => (PHP, *n.get(1)?),
        "php" if n.first().is_some_and(|&m| m < 8) => return Some(i64::MIN),
        "go" if n.first() == Some(&1) => return go_end(*n.get(1)?),
        _ => return None,
    };
    if let Some((_, d)) = table.iter().find(|(k, _)| *k == key) {
        return parse_date(d);
    }
    (key < table[0].0).then_some(i64::MIN)
}

/// Go supports its two newest minors: 1.N ends when 1.N+2 comes out (February / August, from 1.22 in
/// February 2024).
fn go_end(minor: u32) -> Option<i64> {
    if minor < 20 {
        return Some(i64::MIN);
    }
    let next = minor + 2;
    let k = next as i64 - 22;
    let year = 2024 + k.div_euclid(2);
    let month = if k.rem_euclid(2) == 0 { 2 } else { 8 };
    Some(crate::sandbox::spec::days_from_civil(year as i32, month, 11))
}

/// Past its end of support at `today` (days since 1970).
pub fn is_past(tool: &str, version: &str, today: i64) -> bool {
    end_of(tool, version).is_some_and(|end| end < today)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> i64 {
        parse_date(s).unwrap()
    }

    #[test]
    fn lines_end() {
        let t = day("2026-12-07");
        assert!(is_past("node", "18.20.8", t));
        assert!(is_past("node", "20.19.5", t));
        assert!(!is_past("node", "22.21.1", t));
        assert!(!is_past("node", "24.12.0", t));
        assert!(is_past("node", "12.22.0", t), "older than the table");
        assert!(!is_past("node", "40.0.0", t), "newer than the table: unknown");
        assert!(is_past("python", "3.10.11", t));
        assert!(!is_past("python", "3.12.10", t));
        assert!(is_past("python", "2.7.18", t));
        assert!(is_past("python", "3.6.8", t));
        assert!(!is_past("java", "17.0.17", t));
        assert!(!is_past("java", "25.0.1", t));
        assert!(!is_past("java", "1.8.0_462", t));
        assert!(is_past("java", "23.0.2", t));
        assert!(is_past("dotnet", "8.0.416", t));
        assert!(!is_past("dotnet", "10.0.100", t));
        assert!(is_past("ruby", "3.2.6", t));
        assert!(!is_past("php", "8.2.1", t));
        assert!(!is_past("rust", "1.0.0", t));
        assert!(!is_past("node", "", t));
        assert!(!is_past("node", "abc", t));
        // Go: 1.27 and 1.26 are the two newest at the end of 2026
        assert!(!is_past("go", "1.27.3", t));
        assert!(!is_past("go", "1.26.1", t));
        assert!(is_past("go", "1.25.4", t));
        assert!(is_past("go", "1.19", t));
        assert_eq!(java_major("1.8.0_462"), Some(8));
    }
}
