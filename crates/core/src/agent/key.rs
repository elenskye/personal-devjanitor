//! The model Keys, one per [`Provider`]: Windows Credential Manager (generic credentials, [`target`]);
//! elsewhere (Linux tests) an in-memory store. Never in app.db, logs, events or errors: [`Key`]'s `Debug` is redacted and it
//! has no `Display` / `Serialize`.

use super::provider::Provider;
use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// The credential's target name in Credential Manager.
pub const fn target(who: Provider) -> &'static str {
    match who {
        Provider::DeepSeek => "DevJanitor/DeepSeek",
        Provider::Anthropic => "DevJanitor/Anthropic",
    }
}

/// A secret. Only [`Key::expose`] hands out the text (for the request's header).
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// Trimmed; refused when empty, too long or with spaces / control characters inside.
    pub fn new(text: &str) -> Result<Key> {
        let t = text.trim();
        if t.is_empty() || t.len() > 512 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::Refused("not a Key".into()));
        }
        Ok(Key(t.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(<redacted>)")
    }
}

/// Where the Keys live.
pub trait KeyStore: Send + Sync {
    fn get(&self, who: Provider) -> Result<Option<Key>>;
    fn set(&self, who: Provider, key: &Key) -> Result<()>;
    fn clear(&self, who: Provider) -> Result<()>;
}

/// In memory (tests, non-Windows builds): gone when the app quits.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<Provider, Key>>);

impl KeyStore for MemoryStore {
    fn get(&self, who: Provider) -> Result<Option<Key>> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&who).cloned())
    }

    fn set(&self, who: Provider, key: &Key) -> Result<()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(who, key.clone());
        Ok(())
    }

    fn clear(&self, who: Provider) -> Result<()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&who);
        Ok(())
    }
}

/// The platform's store: Credential Manager on Windows, memory elsewhere.
pub fn system_store() -> Box<dyn KeyStore> {
    #[cfg(windows)]
    {
        Box::new(win::CredStore)
    }
    #[cfg(not(windows))]
    {
        Box::new(MemoryStore::default())
    }
}

#[cfg(windows)]
mod win {
    use super::{target, Key, KeyStore, Provider};
    use crate::error::{Error, Result};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };

    pub struct CredStore;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn not_found(e: &windows::core::Error) -> bool {
        e.code() == ERROR_NOT_FOUND.to_hresult()
    }

    fn fail(who: Provider, what: &str, e: windows::core::Error) -> Error {
        // the message is Windows' own words about the call; the Key is never part of it
        Error::io(target(who), std::io::Error::other(format!("{what}: {e}")))
    }

    impl KeyStore for CredStore {
        fn get(&self, who: Provider) -> Result<Option<Key>> {
            let target = wide(target(who));
            let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `target` is NUL-terminated; `cred` is freed with CredFree below.
            let r = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred) };
            match r {
                Err(e) if not_found(&e) => return Ok(None),
                Err(e) => return Err(fail(who, "CredReadW", e)),
                Ok(()) => {}
            }
            // SAFETY: CredReadW succeeded: `cred` points at a CREDENTIALW whose blob is `CredentialBlobSize` bytes.
            let text = unsafe {
                let c = &*cred;
                let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
                let (units, _) = blob.as_chunks::<2>();
                let units: Vec<u16> = units.iter().map(|b| u16::from_le_bytes(*b)).collect();
                let text = String::from_utf16_lossy(&units);
                CredFree(cred as *const _);
                text
            };
            Ok(Key::new(&text).ok())
        }

        fn set(&self, who: Provider, key: &Key) -> Result<()> {
            let mut target = wide(target(who));
            let mut user = wide(&who.name().to_lowercase());
            let mut blob: Vec<u8> = key.expose().encode_utf16().flat_map(u16::to_le_bytes).collect();
            let cred = CREDENTIALW {
                Flags: CRED_FLAGS(0),
                Type: CRED_TYPE_GENERIC,
                TargetName: windows::core::PWSTR(target.as_mut_ptr()),
                Comment: windows::core::PWSTR::null(),
                LastWritten: FILETIME::default(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: windows::core::PWSTR::null(),
                UserName: windows::core::PWSTR(user.as_mut_ptr()),
            };
            // SAFETY: every pointer in `cred` outlives the call.
            let r = unsafe { CredWriteW(&cred, 0) };
            blob.iter_mut().for_each(|b| *b = 0);
            r.map_err(|e| fail(who, "CredWriteW", e))
        }

        fn clear(&self, who: Provider) -> Result<()> {
            let target = wide(target(who));
            // SAFETY: `target` is NUL-terminated.
            match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
                Err(e) if not_found(&e) => Ok(()),
                r => r.map_err(|e| fail(who, "CredDeleteW", e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_checked_and_never_printed() {
        let k = Key::new("  sk-abc123secret  ").unwrap();
        assert_eq!(k.expose(), "sk-abc123secret");
        assert_eq!(format!("{k:?}"), "Key(<redacted>)");
        assert_eq!(format!("{:?}", Some(k.clone())), "Some(Key(<redacted>))");
        for bad in ["", "   ", "sk a", "sk\nb"] {
            assert!(Key::new(bad).is_err(), "{bad:?}");
        }
        let s = MemoryStore::default();
        let (ds, an) = (Provider::DeepSeek, Provider::Anthropic);
        assert_eq!(s.get(ds).unwrap(), None);
        s.set(ds, &k).unwrap();
        assert_eq!((s.get(ds).unwrap(), s.get(an).unwrap()), (Some(k), None), "each its own");
        s.clear(an).unwrap();
        assert!(s.get(ds).unwrap().is_some());
        s.clear(ds).unwrap();
        assert_eq!(s.get(ds).unwrap(), None);
        assert_ne!(target(ds), target(an));
    }
}
