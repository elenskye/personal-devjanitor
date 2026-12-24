//! Typed settings over the `settings` key/value table (one row per field, value = JSON).
//! A missing, unparsable, unknown or out-of-range stored value falls back to the default: settings never
//! fail the app. A patch is validated (and normalised) before anything is written: a bad field refuses the
//! whole patch.

use crate::error::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

pub const MIB: u64 = 1 << 20;
const DEFAULT_IDLE_DAYS: u32 = 30;
const DEFAULT_BIG_MIN_BYTES: u64 = 500 * MIB;
const DEFAULT_BIG_OLD_DAYS: u32 = 90;
/// Day settings: 1 ..= this.
const MAX_DAYS: u32 = 3650;
/// The models the Agent may use; the first is the default. `agent::provider::Provider::of` says whose.
pub const AGENT_MODELS: [&str; 5] =
    ["deepseek-flash", "deepseek-v4-pro", "claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5"];

/// A stored model that has a successor is read as that one.
fn current_model(stored: String) -> String {
    match stored.as_str() {
        "claude-sonnet-5-5" => "claude-sonnet-5-6".into(),
        "claude-opus-5-5" => "claude-opus-5-6".into(),
        _ => stored,
    }
}

/// What the page sees (`Settings` in `src/api/types.ts`). Add a field: its key constant, a line in `get`,
/// in `patch` and in `SettingsPatch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub theme: ThemePref,
    /// A project is idle after this many days without a change outside its deps / build output.
    pub idle_days: u32,
    /// BIG list: files of at least this many allocated bytes.
    pub big_min_bytes: u64,
    /// BIG list: files unchanged this long are marked `old`.
    pub big_old_days: u32,
    /// Clean rule ids left out of one-click cleaning.
    pub skip_rules: Vec<String>,
    /// Privacy folders, full paths (`D:\Diary`), normalised (see [`normalize_folder`]).
    pub privacy: Vec<String>,
    /// The Agent's model, one of [`AGENT_MODELS`]. The Keys are never here (`agent::key`).
    pub agent_model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemePref::System,
            idle_days: DEFAULT_IDLE_DAYS,
            big_min_bytes: DEFAULT_BIG_MIN_BYTES,
            big_old_days: DEFAULT_BIG_OLD_DAYS,
            skip_rules: Vec::new(),
            privacy: Vec::new(),
            agent_model: AGENT_MODELS[0].to_owned(),
        }
    }
}

/// `Partial<Settings>` from the page: absent fields are left alone; unknown fields are ignored
/// (an older page talking to a newer core, or the reverse, must not error).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub theme: Option<ThemePref>,
    pub idle_days: Option<u32>,
    pub big_min_bytes: Option<u64>,
    pub big_old_days: Option<u32>,
    pub skip_rules: Option<Vec<String>>,
    pub privacy: Option<Vec<String>>,
    pub agent_model: Option<String>,
}

const THEME: &str = "theme";
const IDLE_DAYS: &str = "idleDays";
const BIG_MIN_BYTES: &str = "bigMinBytes";
const BIG_OLD_DAYS: &str = "bigOldDays";
const SKIP_RULES: &str = "skipRules";
const PRIVACY: &str = "privacy";
const AGENT_MODEL: &str = "agentModel";

fn days_ok(d: u32) -> bool {
    (1..=MAX_DAYS).contains(&d)
}

pub fn get(conn: &Connection) -> Result<Settings> {
    let d = Settings::default();
    Ok(Settings {
        theme: read(conn, THEME)?.unwrap_or_default(),
        idle_days: read(conn, IDLE_DAYS)?.filter(|&v| days_ok(v)).unwrap_or(d.idle_days),
        big_min_bytes: read(conn, BIG_MIN_BYTES)?.filter(|&v| v >= MIB).unwrap_or(d.big_min_bytes),
        big_old_days: read(conn, BIG_OLD_DAYS)?.filter(|&v| days_ok(v)).unwrap_or(d.big_old_days),
        skip_rules: skip_rules(good(read(conn, SKIP_RULES)?, |s| skip_rules(vec![s]).is_ok()))?,
        privacy: privacy(good(read(conn, PRIVACY)?, |s| privacy(vec![s]).is_ok()))?,
        agent_model: read::<String>(conn, AGENT_MODEL)?
            .map(current_model)
            .filter(|m| AGENT_MODELS.contains(&m.as_str()))
            .unwrap_or(d.agent_model),
    })
}

/// Validates and applies `patch` in one transaction and returns the stored result.
/// Refused (nothing written): days outside 1..=3650, `bigMinBytes` under 1 MiB, an unknown rule id, a
/// privacy entry that is not an absolute drive path.
pub fn patch(conn: &Connection, patch: SettingsPatch) -> Result<Settings> {
    for (name, v) in [("idleDays", patch.idle_days), ("bigOldDays", patch.big_old_days)] {
        if v.is_some_and(|d| !days_ok(d)) {
            return Err(Error::Refused(format!("{name} must be 1..={MAX_DAYS}")));
        }
    }
    if patch.big_min_bytes.is_some_and(|b| b < MIB) {
        return Err(Error::Refused("bigMinBytes must be at least 1 MiB".into()));
    }
    if let Some(m) = patch.agent_model.as_deref().filter(|m| !AGENT_MODELS.contains(m)) {
        return Err(Error::Refused(format!("agentModel must be one of {AGENT_MODELS:?}, not {m:?}")));
    }
    let skip = patch.skip_rules.map(skip_rules).transpose()?;
    let priv_ = patch.privacy.map(privacy).transpose()?;

    let tx = conn.unchecked_transaction()?;
    if let Some(theme) = patch.theme {
        write(&tx, THEME, &theme)?;
    }
    if let Some(v) = patch.idle_days {
        write(&tx, IDLE_DAYS, &v)?;
    }
    if let Some(v) = patch.big_min_bytes {
        write(&tx, BIG_MIN_BYTES, &v)?;
    }
    if let Some(v) = patch.big_old_days {
        write(&tx, BIG_OLD_DAYS, &v)?;
    }
    if let Some(v) = skip {
        write(&tx, SKIP_RULES, &v)?;
    }
    if let Some(v) = priv_ {
        write(&tx, PRIVACY, &v)?;
    }
    if let Some(v) = patch.agent_model {
        write(&tx, AGENT_MODEL, &v)?;
    }
    tx.commit()?;
    get(conn)
}

/// The stored entries that are still valid: one that isn't (a rule that is gone) takes no other with it.
fn good(stored: Option<Vec<Value>>, ok: impl Fn(String) -> bool) -> Vec<String> {
    let texts = stored.unwrap_or_default().into_iter().filter_map(|v| v.as_str().map(str::to_owned));
    texts.filter(|s| ok(s.clone())).collect()
}

/// Known rule ids (or Agent rule ids, `agent:<id>`) only, deduplicated, in the given order.
fn skip_rules(ids: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if crate::clean::rules::rule(&id).is_none() && !crate::clean::rules::is_agent_id(&id) {
            return Err(Error::Refused(format!("no clean rule {id:?}")));
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

/// Key of the main window's state; not a [`Settings`] field: no page shows or sets it.
const WINDOW_MAXIMISED: &str = "windowMaximised";

/// Was the main window maximised when last seen?
pub fn window_maximised(conn: &Connection) -> Result<bool> {
    Ok(read(conn, WINDOW_MAXIMISED)?.unwrap_or(false))
}

pub fn set_window_maximised(conn: &Connection, on: bool) -> Result<()> {
    write(conn, WINDOW_MAXIMISED, &on)
}

/// Normalised absolute folders, deduplicated case-insensitively, in the given order.
fn privacy(paths: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let n = normalize_folder(&p).ok_or_else(|| Error::Refused(format!("not a full folder path: {p:?}")))?;
        if !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n);
        }
    }
    Ok(out)
}

/// `d:/Diary//2026\` → `D:\Diary\2026`; a drive root stays `D:\`. `None` for anything that is not an
/// absolute path on a drive letter (relative, UNC, `.` / `..` parts, characters Windows forbids in names).
pub fn normalize_folder(p: &str) -> Option<String> {
    let p = p.trim();
    let p = p.strip_prefix(r"\\?\").unwrap_or(p);
    let mut chars = p.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?.to_ascii_uppercase();
    if chars.next() != Some(':') {
        return None;
    }
    let rest: &str = chars.as_str();
    if !rest.is_empty() && !rest.starts_with(['\\', '/']) {
        return None; // `C:foo` is relative to C:'s current dir
    }
    let mut parts = Vec::new();
    for c in rest.split(['\\', '/']).filter(|c| !c.is_empty()) {
        if c == "." || c == ".." || c.contains(['<', '>', ':', '"', '|', '?', '*']) || c.chars().any(char::is_control) {
            return None;
        }
        parts.push(c.trim_end_matches([' ', '.']));
    }
    if parts.iter().any(|c| c.is_empty()) {
        return None;
    }
    Some(format!("{letter}:\\{}", parts.join("\\")))
}

/// `Ok(None)` when the key is missing or its value doesn't parse as `T`.
fn read<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>> {
    let raw: Option<String> =
        conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
}

fn write<T: Serialize>(conn: &Connection, key: &str, value: &T) -> Result<()> {
    let json = serde_json::to_string(value)?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, json],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[test]
    fn defaults_on_empty_db() {
        let conn = open_in_memory().unwrap();
        let s = get(&conn).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!((s.theme, s.idle_days, s.big_min_bytes, s.big_old_days), (ThemePref::System, 30, 500 << 20, 90));
        assert!(s.skip_rules.is_empty() && s.privacy.is_empty());
    }

    #[test]
    fn patch_stores_and_returns() {
        let conn = open_in_memory().unwrap();
        let s = patch(&conn, SettingsPatch { theme: Some(ThemePref::Dark), ..Default::default() }).unwrap();
        assert_eq!(s.theme, ThemePref::Dark);
        assert_eq!(get(&conn).unwrap().theme, ThemePref::Dark);
        let raw: String = conn.query_row("SELECT value FROM settings WHERE key='theme'", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, "\"dark\"");
        // empty patch changes nothing
        assert_eq!(patch(&conn, SettingsPatch::default()).unwrap().theme, ThemePref::Dark);
        let p = SettingsPatch {
            theme: Some(ThemePref::Light),
            idle_days: Some(7),
            big_min_bytes: Some(MIB),
            big_old_days: Some(3650),
            skip_rules: Some(vec!["npm".into(), "chrome".into(), "npm".into(), "agent:r1".into()]),
            privacy: Some(vec![r"d:/Diary//".into(), r"D:\diary".into(), r"C:\".into()]),
            agent_model: Some("deepseek-v4-pro".into()),
        };
        let s = patch(&conn, p).unwrap();
        assert_eq!(s.theme, ThemePref::Light);
        assert_eq!((s.idle_days, s.big_min_bytes, s.big_old_days), (7, MIB, 3650));
        assert_eq!(s.skip_rules, ["npm", "chrome", "agent:r1"]);
        assert_eq!(s.agent_model, "deepseek-v4-pro");
        assert_eq!(s.privacy, [r"D:\Diary", r"C:\"]);
        assert_eq!(get(&conn).unwrap(), s);
    }

    #[test]
    fn a_bad_entry_takes_no_other_with_it() {
        let conn = open_in_memory().unwrap();
        write(&conn, PRIVACY, &serde_json::json!([r"D:\Diary", r"..\x", 3, r"E:\Photos"])).unwrap();
        write(&conn, SKIP_RULES, &["npm", "a-rule-of-old", "chrome"]).unwrap();
        let s = get(&conn).unwrap();
        assert_eq!(
            (s.privacy, s.skip_rules),
            (vec![r"D:\Diary".into(), r"E:\Photos".into()], vec!["npm".into(), "chrome".into()])
        );
    }

    #[test]
    fn a_stored_model_moves_to_its_successor() {
        let conn = open_in_memory().unwrap();
        for (stored, now) in [
            ("claude-sonnet-5-5", "claude-sonnet-5-6"),
            ("claude-opus-5-5", "claude-opus-5-6"),
            ("claude-haiku-5-5", "claude-haiku-5-5"),
            ("claude-opus-5-6", "claude-opus-5-6"),
            ("deepseek-chat", AGENT_MODELS[0]),
        ] {
            write(&conn, AGENT_MODEL, &stored).unwrap();
            assert_eq!(get(&conn).unwrap().agent_model, now, "{stored}");
        }
    }

    #[test]
    fn bad_patches_are_refused_whole() {
        let conn = open_in_memory().unwrap();
        let bad = [
            SettingsPatch { idle_days: Some(0), ..Default::default() },
            SettingsPatch { idle_days: Some(3651), ..Default::default() },
            SettingsPatch { big_old_days: Some(0), ..Default::default() },
            SettingsPatch { big_min_bytes: Some(MIB - 1), ..Default::default() },
            SettingsPatch { skip_rules: Some(vec!["nope".into()]), ..Default::default() },
            SettingsPatch { skip_rules: Some(vec!["agent:".into()]), ..Default::default() },
            SettingsPatch { agent_model: Some("deepseek-chat".into()), ..Default::default() },
            SettingsPatch { privacy: Some(vec!["Diary".into()]), ..Default::default() },
            SettingsPatch { privacy: Some(vec![r"\\server\share".into()]), ..Default::default() },
            SettingsPatch { privacy: Some(vec![r"C:\Users\..\Windows".into()]), ..Default::default() },
            SettingsPatch { theme: Some(ThemePref::Dark), privacy: Some(vec!["C:x".into()]), ..Default::default() },
        ];
        for p in bad {
            let e = patch(&conn, p.clone()).unwrap_err();
            assert_eq!(e.code(), "refused", "{p:?}");
        }
        assert_eq!(get(&conn).unwrap(), Settings::default(), "nothing written");
    }

    #[test]
    fn folder_normalisation() {
        assert_eq!(normalize_folder(r"c:\Users\me\").as_deref(), Some(r"C:\Users\me"));
        assert_eq!(normalize_folder("d:").as_deref(), Some(r"D:\"));
        assert_eq!(normalize_folder(r"\\?\E:\x\\y/z").as_deref(), Some(r"E:\x\y\z"));
        assert_eq!(normalize_folder(r"C:\名字 \"), Some(r"C:\名字".into()));
        for bad in ["", "x", r"\Users", "1:\\", r"C:\a\..\b", r"C:\a\.", r"C:\a?b", "C:rel"] {
            assert_eq!(normalize_folder(bad), None, "{bad}");
        }
    }

    #[test]
    fn bad_stored_values_fall_back() {
        let conn = open_in_memory().unwrap();
        let set = |k: &str, v: &str| {
            conn.execute(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [k, v],
            )
            .unwrap();
        };
        for bad in ["\"purple\"", "not json", "42", "null"] {
            set("theme", bad);
            assert_eq!(get(&conn).unwrap().theme, ThemePref::System, "stored {bad}");
        }
        set("idleDays", "0");
        set("bigMinBytes", "5");
        set("bigOldDays", "\"x\"");
        set("skipRules", r#"["bogus"]"#);
        set("privacy", r#"["relative"]"#);
        set("agentModel", r#""gpt-9""#);
        let s = get(&conn).unwrap();
        assert_eq!(Settings { theme: ThemePref::System, ..s }, Settings::default());
    }

    #[test]
    fn window_state_is_no_setting() {
        let conn = open_in_memory().unwrap();
        assert!(!window_maximised(&conn).unwrap());
        set_window_maximised(&conn, true).unwrap();
        assert!(window_maximised(&conn).unwrap());
        assert_eq!(get(&conn).unwrap(), Settings::default());
        set_window_maximised(&conn, false).unwrap();
        assert!(!window_maximised(&conn).unwrap());
    }

    #[test]
    fn json_shape_matches_contract() {
        assert_eq!(
            serde_json::to_string(&Settings::default()).unwrap(),
            r#"{"theme":"system","idleDays":30,"bigMinBytes":524288000,"bigOldDays":90,"skipRules":[],"privacy":[],"agentModel":"deepseek-flash"}"#
        );
        let p: SettingsPatch = serde_json::from_str(r#"{"theme":"light","future":1}"#).unwrap();
        assert_eq!(p.theme, Some(ThemePref::Light));
        let p: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(p, SettingsPatch::default());
        let p: SettingsPatch = serde_json::from_str(
            r#"{"idleDays":5,"bigMinBytes":1048576,"bigOldDays":9,"skipRules":["npm"],"privacy":["D:\\x"]}"#,
        )
        .unwrap();
        assert_eq!((p.idle_days, p.big_min_bytes, p.big_old_days), (Some(5), Some(MIB), Some(9)));
        assert!(serde_json::from_str::<SettingsPatch>(r#"{"theme":"purple"}"#).is_err());
    }
}
