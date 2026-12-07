//! Environment variable helpers with `KN_` primary naming and automatic `LARP_` fallback.
//!
//! Example: `kn_core::env_var("RT")` reads `KN_RT` first and falls back to `LARP_RT`
//! when `KN_RT` is unset, keeping existing user scripts and configs working seamlessly.

use std::ffi::OsString;

fn strip_prefix(name: &str) -> &str {
    name.strip_prefix("KN_")
        .or_else(|| name.strip_prefix("LARP_"))
        .unwrap_or(name)
}

/// Reads `KN_<SUFFIX>` (or `name` if already prefixed), falling back to `LARP_<SUFFIX>`
/// when `KN_<SUFFIX>` is not present in the process environment.
pub fn var(name: &str) -> Result<String, std::env::VarError> {
    let suffix = strip_prefix(name);
    let mut buf = String::with_capacity(5 + suffix.len());
    buf.push_str("KN_");
    buf.push_str(suffix);
    match std::env::var(&buf) {
        Ok(val) => Ok(val),
        Err(std::env::VarError::NotUnicode(os)) => Err(std::env::VarError::NotUnicode(os)),
        Err(std::env::VarError::NotPresent) => {
            buf.clear();
            buf.push_str("LARP_");
            buf.push_str(suffix);
            std::env::var(&buf)
        }
    }
}

/// Reads `KN_<SUFFIX>` as an `OsString`, falling back to `LARP_<SUFFIX>` when unset.
pub fn var_os(name: &str) -> Option<OsString> {
    let suffix = strip_prefix(name);
    let mut buf = String::with_capacity(5 + suffix.len());
    buf.push_str("KN_");
    buf.push_str(suffix);
    std::env::var_os(&buf).or_else(|| {
        buf.clear();
        buf.push_str("LARP_");
        buf.push_str(suffix);
        std::env::var_os(&buf)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_prefix_handles_kn_larp_and_bare_suffix() {
        assert_eq!(strip_prefix("KN_RT"), "RT");
        assert_eq!(strip_prefix("LARP_RT"), "RT");
        assert_eq!(strip_prefix("RT"), "RT");
    }
}
