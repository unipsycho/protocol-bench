//! Embedded clients.agileautomation.ca download credentials (Protocol Bench binary).
//! Shared client login for update check + download only — never put the plaintext in README/docs.

use std::sync::OnceLock;

/// Client portal username (download-only home: /protocolbench/).
pub const CLIENTS_USER: &str = "protocolbench";

/// Base64 of the shared client password (decoded at runtime). Empty = updater disabled.
const PASS_B64: &str = "UHJvVG9vMzQ0VFkjZGVfcnR0NCQ=";

/// Decoded shared client password, or `None` when no password is embedded in this build.
/// Base64 here is only obfuscation, not secrecy: the value ships in every binary, so the portal
/// account must stay download-only and be rotated if it leaks.
pub fn clients_password() -> Option<&'static str> {
    static PASS: OnceLock<Option<String>> = OnceLock::new();
    PASS.get_or_init(|| {
        if PASS_B64.is_empty() {
            return None;
        }
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(PASS_B64)
            .ok()?;
        String::from_utf8(bytes).ok()
    })
    .as_deref()
}
