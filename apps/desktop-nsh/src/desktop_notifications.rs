use crate::{api, state};
use nsh_core::{
    notifications::{Notification, NotificationPermission},
    prelude::*,
    storage::Storage,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, time::Duration};

#[derive(Clone, Default, PartialEq)]
struct Revision(u64);
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Watermark {
    time: u64,
    ids: BTreeSet<String>,
}
impl Watermark {
    fn advance(&mut self, rows: &[api::Notification]) -> usize {
        let incoming = rows
            .iter()
            .filter(|n| {
                !n.read
                    && (n.timestamp > self.time
                        || n.timestamp == self.time && !self.ids.contains(&n.id))
            })
            .count();
        if let Some(t) = rows.iter().map(|n| n.timestamp).max()
            && t >= self.time
        {
            if t > self.time {
                self.ids.clear();
                self.time = t;
            }
            self.ids.extend(
                rows.iter()
                    .filter(|n| n.timestamp == t)
                    .map(|n| n.id.clone()),
            );
        }
        incoming
    }
}
fn prefix(profile: &str) -> String {
    format!("moontv.inbox.{:x}", Sha256::digest(profile))
}
pub fn enabled() -> bool {
    let _ = global::<Revision>().get();
    Storage::get_item(&prefix(&state::session().get().profile)).as_deref() == Some("on")
}
pub fn toggle() {
    let owner = state::session().get_untracked();
    if !owner.connected() {
        return;
    }
    let k = prefix(&owner.profile);
    if enabled() {
        let _ = Storage::set_item(k, "off");
        close_all_notifications();
        set_badge(0);
        global::<Revision>().update(|v| v.0 += 1);
    } else {
        spawn(async move {
            let permission = request_notification_permission().await;
            if state::session().get_untracked().generation != owner.generation {
                return;
            }
            if permission != NotificationPermission::Granted {
                state::toast("Windows 未允许此应用显示系统通知", state::ToastTone::Error);
                return;
            }
            let Ok(rows) = api::notifications(&owner.base, &owner.token).await else {
                state::toast("无法读取站内通知，请重试", state::ToastTone::Error);
                return;
            };
            if state::session().get_untracked().generation != owner.generation {
                return;
            }
            let mut mark = Watermark::default();
            mark.advance(&rows);
            let _ = Storage::set_item(
                format!("{k}.last"),
                serde_json::to_string(&mark).unwrap_or_default(),
            );
            let _ = Storage::set_item(k, "on");
            global::<Revision>().update(|v| v.0 += 1);
        });
    }
}
pub fn install() {
    let opt = computed(|| {
        let s = state::session().get();
        (s.generation, s.connected() && enabled())
    });
    let previous = signal(false);
    let run = signal(0u64);
    effect(move || {
        let (_, active) = opt.get();
        let serial = run.get_untracked().wrapping_add(1);
        run.set(serial);
        if previous.get_untracked() {
            close_all_notifications();
            set_badge(0);
        }
        previous.set(active);
        if !active {
            return;
        }
        let owner = state::session().get_untracked();
        let k = prefix(&owner.profile);
        spawn(async move {
            loop {
                if run.get_untracked() != serial
                    || state::session().get_untracked().generation != owner.generation
                    || !enabled()
                {
                    break;
                }
                if let Ok(rows) = api::notifications(&owner.base, &owner.token).await {
                    if run.get_untracked() != serial
                        || state::session().get_untracked().generation != owner.generation
                        || !enabled()
                    {
                        break;
                    }
                    let mut mark: Watermark = Storage::get_item(&format!("{k}.last"))
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_default();
                    let count = mark.advance(&rows);
                    set_badge(rows.iter().filter(|n| !n.read).count().min(999) as u32);
                    if count == 0
                        || show_notification(
                            Notification::new(
                                &k,
                                "MoonTVPlus",
                                format!("有 {count} 条新站内通知，点击查看"),
                            )
                            .silent(true),
                        )
                        .await
                    {
                        let _ = Storage::set_item(
                            format!("{k}.last"),
                            serde_json::to_string(&mark).unwrap_or_default(),
                        );
                    }
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    });
    spawn(async {
        loop {
            let id = next_notification_press().await;
            let session = state::session().get_untracked();
            if session.connected() && id == prefix(&session.profile) && enabled() {
                state::go(state::Route::Inbox);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_new_unread_notices_advance_at_equal_timestamps() {
        let notice = |id: &str, timestamp, read| api::Notification {
            id: id.into(),
            title: String::new(),
            message: String::new(),
            timestamp,
            read,
            kind: String::new(),
            metadata: Default::default(),
        };
        let mut m = Watermark::default();
        assert_eq!(m.advance(&[notice("a", 20, false)]), 1);
        assert_eq!(
            m.advance(&[
                notice("a", 20, false),
                notice("b", 20, false),
                notice("c", 21, true)
            ]),
            1
        );
        assert_eq!(
            m.advance(&[notice("b", 20, false), notice("c", 21, false)]),
            0
        );
    }
}
