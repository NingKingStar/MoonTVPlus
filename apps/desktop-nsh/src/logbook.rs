//! An append-only local log of product events, for verification. It never
//! receives passwords, tokens or raw query strings.

use std::{fs::OpenOptions, io::Write, sync::Mutex};

use serde_json::Value;

static LOCK: Mutex<()> = Mutex::new(());

/// Where the product log lives when `MOONTV_LOG` is not set: the same app
/// data directory as the settings, so it survives restarts regardless of the
/// working directory the launcher picks.
fn default_log_path() -> std::path::PathBuf {
    let dir = std::env::var("MOONTV_DATA_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("APPDATA")
                .ok()
                .map(|base| std::path::Path::new(&base).join("MoonTVPlus").join("nsh"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    dir.join("product.jsonl")
}

pub fn event(kind: &str, value: Value) {
    let row = serde_json::json!({
        "ms": nsh_core::time::unix_ms(),
        "kind": kind,
        "value": value,
    });
    log::info!("{row}");
    let path = if crate::visual_preview::isolated() {
        crate::visual_preview::data_dir().join("product.jsonl")
    } else {
        std::env::var("MOONTV_LOG")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| default_log_path())
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _guard = LOCK.lock();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{row}");
    }
}

/// A URL safe to log: scheme, host, port and path; the query is dropped
/// because media URLs can carry signatures.
pub fn safe_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(url) => {
            let path = if url.host_str() == Some("127.0.0.1") && url.path().starts_with("/r/") {
                "/r/[redacted]"
            } else if url.host_str() == Some("127.0.0.1") && url.path().starts_with("/offline/") {
                "/offline/[redacted]"
            } else if url.host_str() == Some("127.0.0.1") && url.path().starts_with("/quality/") {
                "/quality/[redacted]"
            } else {
                url.path()
            };
            format!("{}{path}", url.origin().ascii_serialization())
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn omits_relay_capabilities_and_signed_queries() {
        assert_eq!(
            super::safe_url("http://127.0.0.1:123/r/private?u=secret"),
            "http://127.0.0.1:123/r/[redacted]"
        );
        assert_eq!(
            super::safe_url("https://tv.example/show?token=secret"),
            "https://tv.example/show"
        );
    }
}
