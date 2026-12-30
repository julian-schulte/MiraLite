//! Native OS Keychain storage for sensitive credentials (Windows Credential Manager / macOS Keychain).
//!
//! Stores per-profile secrets (currently the Bambu Lab LAN Access Code) outside plaintext `.toml`
//! files. Gracefully falls back if an OS keychain backend is unavailable (e.g. headless CI).

const KEYCHAIN_SERVICE: &str = "MiraLite";

fn bambu_entry_key(profile_id: &str) -> String {
    format!("bambu_access_code:{profile_id}")
}

/// Store or clear a profile's Bambu Lab LAN Access Code in the native OS keychain.
/// Returns `true` when the OS keychain operation succeeded (so callers may omit plaintext from TOML).
pub fn store_bambu_access_code(profile_id: &str, code: &str) -> bool {
    let key = bambu_entry_key(profile_id);
    let Ok(entry) = keyring::Entry::new(KEYCHAIN_SERVICE, &key) else {
        return false;
    };
    let trimmed = code.trim();
    if trimmed.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => true,
            Err(e) => {
                tracing::warn!("Failed clearing Bambu credential from OS keychain: {e}");
                false
            }
        }
    } else {
        match entry.set_password(trimmed) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("Failed saving Bambu credential to OS keychain: {e}");
                false
            }
        }
    }
}

/// Load a profile's Bambu Lab LAN Access Code from the native OS keychain, if stored.
pub fn load_bambu_access_code(profile_id: &str) -> Option<String> {
    let key = bambu_entry_key(profile_id);
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &key).ok()?;
    match entry.get_password() {
        Ok(pw) if !pw.trim().is_empty() => Some(pw),
        _ => None,
    }
}

/// Delete a profile's Bambu Lab LAN Access Code from the native OS keychain (e.g. on profile delete).
pub fn delete_bambu_access_code(profile_id: &str) {
    let key = bambu_entry_key(profile_id);
    if let Ok(entry) = keyring::Entry::new(KEYCHAIN_SERVICE, &key) {
        let _ = entry.delete_credential();
    }
}

pub fn keychain_supported_on_platform() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_profile_scoped_keychain_keys() {
        assert_eq!(bambu_entry_key("default"), "bambu_access_code:default");
        assert_eq!(bambu_entry_key("work-desk"), "bambu_access_code:work-desk");
    }
}
