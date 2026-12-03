use super::*;
use crate::source_speed::{self, Criterion, Sample};

#[derive(Clone, PartialEq)]
struct ResultRow {
    source: String,
    name: String,
    sample: Result<Sample, String>,
    weight: i64,
}

fn ranked(rows: &[ResultRow], opts: source_speed::Options) -> Vec<ResultRow> {
    let speed = rows
        .iter()
        .filter_map(|r| r.sample.as_ref().ok())
        .map(|s| s.kbps)
        .fold(1.0, f64::max);
    let height = rows
        .iter()
        .filter_map(|r| r.sample.as_ref().ok()?.height)
        .max()
        .unwrap_or(1);
    let score = |r: &ResultRow| {
        r.sample
            .as_ref()
            .map_or(-1.0, |s| s.score(opts, speed, height))
    };
    let mut sorted = rows.to_vec();
    sorted.sort_by(|a, b| {
        score(b)
            .total_cmp(&score(a))
            .then_with(|| b.weight.cmp(&a.weight))
            .then_with(|| a.source.cmp(&b.source))
    });
    sorted
}
#[derive(Clone, Copy)]
struct ProbeControls {
    key: Signal<Option<(u64, u64)>>,
    rows: Signal<Vec<ResultRow>>,
    version: Signal<u64>,
    busy: Signal<bool>,
    status: Signal<String>,
    attempted: Signal<bool>,
}
impl Default for ProbeControls {
    fn default() -> Self {
        Self {
            key: signal(None),
            rows: signal(Vec::new()),
            version: signal(0),
            busy: signal(false),
            status: signal(String::new()),
            attempted: signal(false),
        }
    }
}
pub fn install() {
    let _ = global::<ProbeControls>().get_untracked();
}

pub fn controls(open: Memo<bool>) -> AnyElement {
    // The rail can remount during playback. A probe belongs to this account and
    // load token, so reopening its tab reuses both the running job and results.
    let cache = global::<ProbeControls>().get_untracked();
    let rows = cache.rows;
    let version = cache.version;
    let busy = cache.busy;
    let status = cache.status;
    let player = state::player().get_untracked();
    let key = (
        state::session().get_untracked().generation,
        player.load_token,
    );
    if cache.key.get_untracked() != Some(key) {
        version.update(|v| *v = v.wrapping_add(1));
        busy.set(false);
        rows.set(Vec::new());
        status.set(String::new());
        cache.key.set(Some(key));
        cache.attempted.set(false);
    }
    let prefs = computed(|| state::settings().get().source_test);
    let run = move || {
        if busy.get_untracked() {
            return;
        }
        let p = state::player().get_untracked();
        let Some(work) = p.work else {
            return;
        };
        let index = p.queue.get(p.index).map_or(0, |q| q.index);
        let session = state::session().get_untracked();
        let generation = p.load_token;
        let id = version.get_untracked().wrapping_add(1);
        version.set(id);
        let opts = prefs.get_untracked();
        let mut candidates = work.candidates;
        candidates.sort_by_key(|c| std::cmp::Reverse(c.weight));
        // Long catalogs remain manually playable. The quick path tests only
        // the first three in provider weight order; full mode tests all.
        let total = candidates.len();
        if !opts.thorough {
            candidates.truncate(3);
        }
        let count = candidates.len();
        busy.set(true);
        rows.set(Vec::new());
        cache.attempted.set(true);
        state::spawn_global(async move {
            let valid = || {
                version.get_untracked() == id
                    && state::route() == Route::Player
                    && state::player().get_untracked().load_token == generation
                    && state::session().get_untracked().generation == session.generation
            };
            for (n, c) in candidates.into_iter().enumerate() {
                if !valid() {
                    return;
                }
                status.set(format!("正在采样 {}（{}/{}）", c.source_name, n + 1, count));
                let reply = async {
                    let full = if c.episodes.is_empty() {
                        if !session.connected() {
                            return Err("没有可采样的剧集".into());
                        }
                        crate::api::detail(
                            &session.base,
                            &session.token,
                            &c.source,
                            &c.id,
                            Some(&c),
                        )
                        .await
                        .map_err(|e| e.message())?
                    } else {
                        c.clone()
                    };
                    if !valid() {
                        return Err("采样已结束".into());
                    }
                    let raw = crate::api::media_url(&session.base, &full, index)
                        .ok_or("此源没有对应集数")?;
                    let url = if let Some(headers) =
                        full.episode_headers.get(index).filter(|h| !h.is_empty())
                    {
                        crate::relay::script_url(
                            &crate::model::resolve_url(&session.base, &full.episodes[index]),
                            headers,
                        )
                        .ok_or("无法准备片源请求头")?
                    } else {
                        crate::relay::url(&raw).unwrap_or(raw)
                    };
                    source_speed::sample(url, opts.thorough, opts.timeout_ms).await
                }
                .await;
                if !valid() {
                    return;
                }
                rows.update(|r| {
                    r.push(ResultRow {
                        source: c.source,
                        name: c.source_name,
                        sample: reply,
                        weight: c.weight,
                    })
                });
            }
            busy.set(false);
            status.set(format!("已完成 {count}/{total} 个片源的媒体采样"));
        });
    };
    effect(move || {
        if open.get()
            && prefs.get_untracked().automatic
            && !cache.attempted.get_untracked()
            && state::session().get_untracked().connected()
        {
            run();
        }
    });
    view()
        .gap(px(6.0))
        .child(field_label("片源测速与优选"))
        .child(dynamic(move || {
            let on = prefs.get().automatic;
            button(
                if on {
                    "打开片源栏时自动采样 · 开"
                } else {
                    "打开片源栏时自动采样 · 关"
                },
                Btn::Secondary,
                move || {
                    state::update_settings(|s| s.source_test.automatic = !on);
                    if !on && !cache.attempted.get_untracked() {
                        run();
                    }
                },
            )
        }))
        .child(dynamic(move || {
            let current = prefs.get();
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(
                    [
                        ("速度", Criterion::Speed),
                        ("分辨率", Criterion::Resolution),
                        ("综合", Criterion::Balanced),
                    ]
                    .into_iter()
                    .map(|(label, criterion)| {
                        button(
                            label,
                            if current.criterion == criterion {
                                Btn::Primary
                            } else {
                                Btn::Ghost
                            },
                            move || state::update_settings(|s| s.source_test.criterion = criterion),
                        )
                    }),
                )
                .child(button(
                    if current.thorough {
                        "完整采样"
                    } else {
                        "快速 · 前三源"
                    },
                    Btn::Secondary,
                    move || state::update_settings(|s| s.source_test.thorough = !current.thorough),
                ))
                .child(button(
                    format!("测速时限 {} 秒", current.timeout_ms / 1000),
                    Btn::Secondary,
                    move || {
                        state::update_settings(|s| {
                            s.source_test.timeout_ms = [4000, 10000, 20000, 30000]
                                .into_iter()
                                .find(|n| *n > current.timeout_ms)
                                .unwrap_or(4000);
                        })
                    },
                ))
                .children((current.criterion == Criterion::Balanced).then(|| {
                    view()
                        .flex_row()
                        .gap(px(4.0))
                        .children([20, 40, 60, 80].into_iter().map(|w| {
                            button(
                                format!("速度 {w}%"),
                                if current.speed_weight == w {
                                    Btn::Primary
                                } else {
                                    Btn::Ghost
                                },
                                move || state::update_settings(|s| s.source_test.speed_weight = w),
                            )
                        }))
                }))
                .into_element()
        }))
        .child(dynamic(move || {
            if busy.get() {
                button("停止采样", Btn::Secondary, move || {
                    version.update(|i| *i = i.wrapping_add(1));
                    busy.set(false);
                    status.set("已停止，保留完成的结果".into());
                })
            } else {
                button("开始测速", Btn::Secondary, run)
            }
        }))
        .child(text(move || status.get()).text_color(muted()))
        .child(dynamic(move || {
            let current = prefs.get();
            view()
                .gap(px(5.0))
                .children(ranked(&rows.get(), current).into_iter().map(|row| {
                    match row.sample {
                        Ok(s) => button(
                            format!(
                                "{} · {:.0} kb/s · {} ms · {}",
                                row.name,
                                s.kbps,
                                s.latency_ms,
                                s.height
                                    .map_or_else(|| "未知分辨率".into(), |h| format!("{h}p"))
                            ),
                            Btn::Secondary,
                            move || state::switch_player_source(row.source.clone()),
                        ),
                        Err(e) => text(format!("{} · {}", row.name, e))
                            .text_color(muted())
                            .into_element(),
                    }
                }))
                .into_element()
        }))
        .into_element()
}
