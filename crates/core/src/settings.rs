//! Typed settings over the `settings` key/value table (one row per field, value = JSON).
//! A missing, unparsable or unknown stored value falls back to the default: settings never fail the app.

use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

/// What the page sees (`Settings` in `src/api/types.ts`). Grows in later phases: add a field, its
/// key constant, a line in `get` and in `patch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub theme: ThemePref,
}

/// `Partial<Settings>` from the page: absent fields are left alone; unknown fields are ignored
/// (an older page talking to a newer core, or the reverse, must not error).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub theme: Option<ThemePref>,
}

const THEME: &str = "theme";

pub fn get(conn: &Connection) -> Result<Settings> {
    Ok(Settings { theme: read(conn, THEME)?.unwrap_or_default() })
}

/// Applies `patch` in one transaction and returns the stored result.
pub fn patch(conn: &Connection, patch: SettingsPatch) -> Result<Settings> {
    let tx = conn.unchecked_transaction()?;
    if let Some(theme) = patch.theme {
        write(&tx, THEME, &theme)?;
    }
    tx.commit()?;
    get(conn)
}

/// `Ok(None)` when the key is missing or its value doesn't parse as `T`.
fn read<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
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
        assert_eq!(get(&conn).unwrap(), Settings { theme: ThemePref::System });
    }

    #[test]
    fn patch_stores_and_returns() {
        let conn = open_in_memory().unwrap();
        let s = patch(&conn, SettingsPatch { theme: Some(ThemePref::Dark) }).unwrap();
        assert_eq!(s.theme, ThemePref::Dark);
        assert_eq!(get(&conn).unwrap().theme, ThemePref::Dark);
        let raw: String =
            conn.query_row("SELECT value FROM settings WHERE key='theme'", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, "\"dark\"");
        // empty patch changes nothing
        assert_eq!(patch(&conn, SettingsPatch::default()).unwrap().theme, ThemePref::Dark);
        assert_eq!(patch(&conn, SettingsPatch { theme: Some(ThemePref::Light) }).unwrap().theme, ThemePref::Light);
    }

    #[test]
    fn bad_stored_values_fall_back() {
        let conn = open_in_memory().unwrap();
        for bad in ["\"purple\"", "not json", "42", "null"] {
            conn.execute(
                "INSERT INTO settings(key, value) VALUES ('theme', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [bad],
            )
            .unwrap();
            assert_eq!(get(&conn).unwrap().theme, ThemePref::System, "stored {bad}");
        }
    }

    #[test]
    fn json_shape_matches_contract() {
        assert_eq!(serde_json::to_string(&Settings::default()).unwrap(), r#"{"theme":"system"}"#);
        let p: SettingsPatch = serde_json::from_str(r#"{"theme":"light","future":1}"#).unwrap();
        assert_eq!(p.theme, Some(ThemePref::Light));
        let p: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(p, SettingsPatch::default());
        assert!(serde_json::from_str::<SettingsPatch>(r#"{"theme":"purple"}"#).is_err());
    }
}
