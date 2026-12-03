use regex::Regex;
use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}
#[derive(Clone)]
pub struct Rule {
    pub source: String,
    pub code: String,
    pub version: u64,
}
fn custom(rule: &Rule, list: &str) -> Option<String> {
    if rule.code.trim().is_empty() || rule.code.len() > 256 * 1024 || list.len() > 1024 * 1024 {
        return None;
    }
    ACTIVE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 2).then_some(n + 1)
        })
        .ok()?;
    let _slot = Slot;
    let dir = std::env::var_os("MOONTV_MEDIA_TOOLS_TEST")
        .filter(|_| cfg!(debug_assertions))
        .map(std::path::PathBuf::from)
        .or_else(|| {
            Some(
                std::env::current_exe()
                    .ok()?
                    .parent()?
                    .join("runtime/media"),
            )
        })?;
    let path = dir.join("moontv-manifest-filter.exe").canonicalize().ok()?;
    static PARAM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\w+)\s*:\s*(?:string|number|boolean|any|void|never|unknown|object)\s*([,)])")
            .unwrap()
    });
    static RET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\)\s*:\s*(?:string|number|boolean|any|void|never|unknown|object)\s*\{")
            .unwrap()
    });
    static VAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(const|let|var)\s+(\w+)\s*:\s*(?:string|number|boolean|any|void|never|unknown|object)\s*=").unwrap()
    });
    let code = PARAM.replace_all(&rule.code, "$1$2");
    let code = RET.replace_all(&code, ") {");
    let code = VAR.replace_all(&code, "$1 $2 =");
    let script = format!(
        "(function(){{\n{code}\nreturn filterAdsFromM3U8({},{});\n}})()",
        serde_json::to_string(&rule.source).ok()?,
        serde_json::to_string(list).ok()?
    );
    let mut child = Command::new(&path)
        .current_dir(path.parent()?)
        .creation_flags(0x08000000)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let written = child.stdin.take()?.write_all(script.as_bytes());
    let out = child.wait_with_output().ok()?;
    if written.is_err() || !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}
fn plain(list: &str) -> bool {
    list.starts_with("#EXTM3U")
        && list.contains("#EXT-X-ENDLIST")
        && list.contains("#EXTINF:")
        && ![
            "#EXT-X-STREAM-INF",
            "#EXT-X-KEY:",
            "#EXT-X-MAP:",
            "#EXT-X-BYTERANGE",
            "#EXT-X-PART:",
            "#EXT-X-GAP",
        ]
        .iter()
        .any(|tag| list.contains(tag))
}
fn media(list: &str) -> Vec<&str> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}
fn retained(original: &[&str], candidate: &str) -> Option<Vec<bool>> {
    if !candidate.starts_with("#EXTM3U") {
        return None;
    }
    let keep = media(candidate);
    if keep.is_empty() {
        return None;
    }
    let mut rest = keep.iter().peekable();
    let mut mask = Vec::new();
    for uri in original {
        let yes = rest.peek() == Some(&uri);
        if yes {
            rest.next();
        }
        mask.push(yes);
    }
    rest.peek().is_none().then_some(mask)
}
pub fn apply(rule: &Rule, list: &str) -> String {
    if !plain(list) {
        return list.into();
    }
    let original = media(list);
    let custom = custom(rule, list).and_then(|s| retained(&original, &s));
    let keep = custom.unwrap_or_else(|| {
        original
            .iter()
            .map(|p| {
                ![
                    "sponsor",
                    "/ad/",
                    "/ads/",
                    "advert",
                    "/adjump",
                    "redtraffic",
                ]
                .iter()
                .any(|kw| p.to_ascii_lowercase().contains(kw))
            })
            .collect()
    });
    if keep.iter().all(|v| *v) || !keep.iter().any(|v| *v) {
        return list.into();
    }
    let mut result = Vec::new();
    let mut block = Vec::new();
    let mut index = 0;
    let mut gap = false;
    let mut previous = false;
    for line in list.lines() {
        let l = line.trim();
        if l.starts_with("#EXTINF:") {
            if !block.is_empty() {
                return list.into();
            }
            block.push(line);
        } else if !l.is_empty() && !l.starts_with('#') {
            let Some(&yes) = keep.get(index) else {
                return list.into();
            };
            index += 1;
            if block.is_empty() {
                return list.into();
            }
            if yes {
                if gap && previous && result.last() != Some(&"#EXT-X-DISCONTINUITY") {
                    result.push("#EXT-X-DISCONTINUITY");
                }
                result.append(&mut block);
                result.push(line);
                previous = true;
                gap = false;
            } else {
                block.clear();
                gap = true;
            }
        } else if !block.is_empty() {
            block.push(line);
        } else if l == "#EXT-X-DISCONTINUITY" {
            gap = true;
        } else {
            result.push(line);
        }
    }
    if !block.is_empty() || index != keep.len() {
        return list.into();
    }
    result.join("\n") + "\n"
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_segment_removals_from_a_custom_rule_can_reach_the_relay() {
        let input =
            "#EXTM3U\n#EXTINF:1,\na.ts\n#EXTINF:1,\ntrailer.ts\n#EXTINF:1,\nc.ts\n#EXT-X-ENDLIST\n";
        assert!(retained(&media(input), "#EXTM3U\nhttp://not-in-original/x.ts").is_none());
        if std::env::var_os("MOONTV_MEDIA_TOOLS_TEST").is_none() {
            return;
        }
        let rule=Rule{source:"fixture".into(),version:7,code:"function filterAdsFromM3U8(type: string, input: string): string { if(typeof std !== 'undefined' || typeof fetch !== 'undefined') throw Error(); return input.replace('#EXTINF:1,\\ntrailer.ts\\n',''); }".into()};
        let result = apply(&rule, input);
        assert!(!result.contains("trailer.ts"));
        assert!(result.contains("#EXT-X-DISCONTINUITY\n#EXTINF:1,\nc.ts"));
        let bad = Rule {
            code: "function filterAdsFromM3U8(){while(true){}}".into(),
            ..rule
        };
        assert_eq!(apply(&bad, input), input);
    }
}
