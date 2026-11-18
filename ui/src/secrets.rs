//! Saved passwords, kept in the system credential store (Secret Service on Linux, Credential Manager on Windows,
//! Keychain on macOS) under service "rustora" and account `user@connect string` — never in the settings file. Passwords saved
//! under the app's former name, OraDev (service "oradev"), are moved over when first read.
//! The web build has no such store, so it saves no passwords.

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    fn entry(user: &str, cs: &str) -> keyring::Result<keyring::Entry> { keyring::Entry::new("rustora", &format!("{user}@{cs}")) }
    fn old_entry(user: &str, cs: &str) -> keyring::Result<keyring::Entry> { keyring::Entry::new("oradev", &format!("{user}@{cs}")) }

    pub const AVAILABLE: bool = true;

    pub fn load(user: &str, cs: &str) -> Option<String> {
        entry(user, cs).and_then(|e| e.get_password()).ok().or_else(|| {
            let p = old_entry(user, cs).and_then(|e| e.get_password()).ok()?;
            if store(user, cs, &p).is_ok() { let _ = old_entry(user, cs).and_then(|e| e.delete_credential()); }
            Some(p)
        })
    }

    pub fn store(user: &str, cs: &str, password: &str) -> Result<(), String> {
        entry(user, cs).and_then(|e| e.set_password(password)).map_err(|e| e.to_string())
    }

    pub fn forget(user: &str, cs: &str) {
        let _ = entry(user, cs).and_then(|e| e.delete_credential());
        let _ = old_entry(user, cs).and_then(|e| e.delete_credential());
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    pub const AVAILABLE: bool = false;
    pub fn load(_: &str, _: &str) -> Option<String> { None }
    pub fn store(_: &str, _: &str, _: &str) -> Result<(), String> { Ok(()) }
    pub fn forget(_: &str, _: &str) {}
}

pub use imp::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    /// Round trip through the real credential store; run explicitly: cargo test -p ui -- --ignored keyring
    #[test]
    #[ignore]
    fn keyring_round_trip() {
        let (u, cs) = ("rustora-selftest", "localhost/TEST");
        super::store(u, cs, "s3cret").unwrap();
        assert_eq!(super::load(u, cs).as_deref(), Some("s3cret"));
        super::forget(u, cs);
        assert_eq!(super::load(u, cs), None);
    }
}
