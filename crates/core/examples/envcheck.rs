//! CI check of ENV detection on a real Windows machine (GitHub's windows-latest runner):
//!
//! ```text
//! cargo run --release -p devjanitor-core --example envcheck -- [--summary <file>]
//! ```
//!
//! Runs `env::report` on the machine as it is (no scan, so no sizes) and prints every tool found.
//! Fails unless each of [`MUST`] is found with a version and an existing folder, and every tool with more
//! than one version row has exactly one default. `--summary <file>`: append the table as markdown
//! (`$GITHUB_STEP_SUMMARY`).
//!
//! Exit: 0 pass, 1 check failed, 2 usage error.

use devjanitor_core::clean;
use devjanitor_core::env::{self, EnvReport, Sys};
use devjanitor_core::settings::Settings;
use devjanitor_core::Mode;
use std::fmt::Write as _;
use std::path::Path;

/// Tool ids the runner has (Node, Python, Java, .NET, Go, Visual Studio, Rust, Android SDK).
const MUST: [&str; 8] = ["node", "python", "java", "dotnet", "go", "vs", "rust", "android"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let summary = match args.as_slice() {
        [] => None,
        [flag, file] if flag == "--summary" => Some(file.clone()),
        _ => {
            eprintln!("usage: envcheck [--summary <file>]");
            std::process::exit(2);
        }
    };
    let r = env::report(&Sys::real(), &[], &clean::Env::for_mode(Mode::Real), &Settings::default());
    let table = table(&r);
    println!("{table}");
    let problems = check(&r, &|p| Path::new(p).exists());
    for p in &problems {
        eprintln!("envcheck: {p}");
    }
    if let Some(file) = summary {
        let mut md = format!("## ENV detection ({} ms)\n\n{table}\n", r.took_ms);
        for p in &problems {
            let _ = writeln!(md, "- **{p}**");
        }
        use std::io::Write as _;
        let ok = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut f| f.write_all(md.as_bytes()));
        if let Err(e) = ok {
            eprintln!("envcheck: summary not written: {e}");
        }
    }
    std::process::exit(if problems.is_empty() { 0 } else { 1 });
}

/// A markdown table: group, tool, version rows (default `*`, old `OLD`), who, path.
fn table(r: &EnvReport) -> String {
    let mut s = String::from("| group | tool | version | by | path |\n|---|---|---|---|---|\n");
    for g in &r.groups {
        let group = serde_json::to_value(g.id).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        for t in &g.tools {
            let name = match &t.note {
                Some(n) => format!("{} ({n})", t.name),
                None => t.name.clone(),
            };
            for v in &t.versions {
                let mark = if v.is_default {
                    " *"
                } else if v.old {
                    " OLD"
                } else {
                    ""
                };
                let version = v.version.as_deref().unwrap_or("?");
                let by = v.by.as_deref().unwrap_or("");
                let _ = writeln!(s, "| {group} | {name} | {} [{version}]{mark} | {by} | {} |", v.label, v.path);
            }
            for d in &t.data {
                let _ = writeln!(s, "| {group} | {name} | data: {} | | {} |", d.name, d.path);
            }
        }
    }
    let _ = write!(s, "\n{} ms", r.took_ms);
    s
}

/// What is wrong with the report (empty = pass).
fn check(r: &EnvReport, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let tools: Vec<&env::EnvTool> = r.groups.iter().flat_map(|g| &g.tools).collect();
    for id in MUST {
        let Some(t) = tools.iter().find(|t| t.id == id) else {
            out.push(format!("{id}: not found"));
            continue;
        };
        if !t.versions.iter().any(|v| v.version.is_some()) {
            out.push(format!("{id}: no version"));
        }
        for v in &t.versions {
            if !exists(&v.path) {
                out.push(format!("{id}: {} does not exist", v.path));
            }
        }
    }
    for t in &tools {
        let defaults = t.versions.iter().filter(|v| v.is_default).count();
        if t.versions.len() > 1 && defaults != 1 {
            out.push(format!("{}: {defaults} defaults among {} versions", t.id, t.versions.len()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use devjanitor_core::env::{EnvGroup, EnvTool, EnvVersion, Group};

    fn v(path: &str, version: Option<&str>, default: bool) -> EnvVersion {
        EnvVersion {
            label: version.unwrap_or("x").into(),
            version: version.map(Into::into),
            path: path.into(),
            bytes: None,
            by: None,
            is_default: default,
            old: false,
            node: None,
        }
    }

    fn tool(id: &str, versions: Vec<EnvVersion>) -> EnvTool {
        EnvTool { id: id.into(), name: id.into(), note: None, versions, data: Vec::new() }
    }

    #[test]
    fn checks_what_the_runner_must_have() {
        let all = |extra: Vec<EnvTool>| {
            let mut tools: Vec<EnvTool> =
                MUST.iter().map(|id| tool(id, vec![v(&format!("C:\\{id}"), Some("1.0"), true)])).collect();
            tools.extend(extra);
            EnvReport {
                groups: vec![EnvGroup { id: Group::Lang, tools }],
                unknown: Vec::new(),
                unscanned: Vec::new(),
                took_ms: 1,
            }
        };
        let yes = |_: &str| true;
        assert!(check(&all(Vec::new()), &yes).is_empty());
        assert_eq!(check(&all(Vec::new()), &|p: &str| p != "C:\\go"), vec!["go: C:\\go does not exist"]);
        let two = tool("deno", vec![v("C:\\a", Some("2"), false), v("C:\\b", Some("1"), false)]);
        assert_eq!(check(&all(vec![two]), &yes), vec!["deno: 0 defaults among 2 versions"]);
        let mut r = all(Vec::new());
        r.groups[0].tools.retain(|t| t.id != "vs");
        r.groups[0].tools[0].versions[0].version = None;
        assert_eq!(check(&r, &yes), vec!["node: no version", "vs: not found"]);
        assert!(table(&r).contains("| lang | python | 1.0 [1.0] * |"));
    }
}
