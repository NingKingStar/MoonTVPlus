use crate::{
    danmaku::{self, Choice, Comment},
    state,
    ui::{
        theme::*,
        widgets::{Btn, button},
    },
};
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub struct Comments {
    lifecycle: Owner,
    video: ElementRef,
    cache: Signal<CommentCache>,
    rules: Signal<Vec<danmaku::Rule>>,
    compiled: Stored<Rc<regex::RegexSet>>,
    rules_ready: Signal<bool>,
    rules_busy: Signal<bool>,
    generation: Signal<u64>,
    data: Signal<Rc<Vec<Comment>>>,
    visible_data: Memo<Rc<Vec<Comment>>>,
    enabled: Signal<bool>,
    message: Signal<String>,
    animes: Signal<Vec<Choice>>,
    episodes: Signal<Vec<Choice>>,
    draft: Signal<String>,
}
enum Action {
    Match(String),
    Search(String),
    Episodes(i64),
    Load(i64),
}
enum ResultList {
    Shows(Vec<Choice>),
    Episodes(Vec<Choice>),
    Comments(i64, Rc<Vec<Comment>>),
}

const CACHE_LIMIT: usize = 4 * 1024 * 1024;
#[derive(Clone, Default, PartialEq)]
struct CommentCache {
    entries: std::collections::VecDeque<(i64, Rc<Vec<Comment>>, usize)>,
    bytes: usize,
    revision: u64,
}
impl CommentCache {
    fn get(&self, id: i64) -> Option<Rc<Vec<Comment>>> {
        self.entries
            .iter()
            .find(|(key, _, _)| *key == id)
            .map(|(_, v, _)| v.clone())
    }
    fn insert(&mut self, id: i64, rows: Rc<Vec<Comment>>) {
        if self.get(id).is_some() {
            return;
        }
        let bytes = rows.capacity() * std::mem::size_of::<Comment>()
            + rows.iter().map(|r| r.message.capacity()).sum::<usize>();
        if bytes > CACHE_LIMIT {
            return;
        }
        while self.entries.len() >= 8 || self.bytes + bytes > CACHE_LIMIT {
            if let Some((_, _, size)) = self.entries.pop_front() {
                self.bytes -= size;
            } else {
                break;
            }
        }
        self.bytes += bytes;
        self.entries.push_back((id, rows, bytes));
    }
}
impl Comments {
    pub fn new(video: ElementRef) -> Self {
        let data = signal(Rc::new(Vec::<Comment>::new()));
        let limit = computed(|| state::settings().get().comments.episode_limit as usize);
        let visible_data = computed(move || {
            let rows = data.get();
            let limit = limit.get();
            if limit == 0 || rows.len() <= limit {
                rows
            } else {
                Rc::new(
                    (0..limit)
                        .map(|i| rows[i * rows.len() / limit].clone())
                        .collect(),
                )
            }
        });
        let c = Self {
            lifecycle: Owner::current(),
            video,
            cache: signal(CommentCache::default()),
            rules: signal(vec![]),
            compiled: stored(Rc::new(regex::RegexSet::empty())),
            rules_ready: signal(false),
            rules_busy: signal(false),
            generation: signal(0),
            data,
            visible_data,
            enabled: signal(
                state::session().get_untracked().connected()
                    && !state::settings().get_untracked().comments.disable_auto,
            ),
            message: signal(String::new()),
            animes: signal(vec![]),
            episodes: signal(vec![]),
            draft: signal(String::new()),
        };
        let token = computed(|| state::player().get().load_token);
        effect(move || {
            token.get();
            let p = state::player().get_untracked();
            c.generation.set(c.generation.get_untracked() + 1);
            c.data.set(Rc::new(vec![]));
            c.message.set(String::new());
            c.animes.set(vec![]);
            c.episodes.set(vec![]);
            c.draft.set(p.trace.map(|t| t.title).unwrap_or_default());
            if c.enabled.get_untracked() {
                c.auto_match();
            }
        });
        if state::session().get_untracked().connected() {
            c.sync_rules(None);
        }
        c
    }

    fn sync_rules(self, rows: Option<Vec<danmaku::Rule>>) {
        if self.rules_busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        if !owner.connected() {
            return;
        }
        self.rules_busy.set(true);
        self.lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    if let Some(rows) = rows {
                        danmaku::save_rules(&owner.base, &owner.token, &rows).await?;
                    }
                    let saved = danmaku::rules(&owner.base, &owner.token).await?;
                    let compiled = danmaku::compile_rules(&saved)?;
                    Ok::<_, crate::api::ApiError>((saved, compiled))
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                self.rules_busy.set(false);
                match result {
                    Ok((rows, set)) => {
                        self.compiled.replace(Rc::new(set));
                        self.rules.set(rows);
                        self.rules_ready.set(true);
                    }
                    Err(e) => {
                        self.message.set(e.message());
                        self.rules_ready.set(false);
                    }
                }
            })
        });
    }

    fn editor(self) -> AnyElement {
        let draft = signal(String::new());
        let regex = signal(false);
        let editing = signal(None::<usize>);
        let save = move || {
            if self.rules_busy.get_untracked() || !self.rules_ready.get_untracked() {
                return;
            }
            let text = draft.get_untracked();
            if text.trim().is_empty() {
                return;
            }
            let mut rules = self.rules.get_untracked();
            let i = editing.get_untracked();
            let mut rule = danmaku::Rule {
                keyword: text,
                kind: if regex.get_untracked() {
                    "regex"
                } else {
                    "normal"
                }
                .into(),
                enabled: true,
                id: None,
            };
            if let Some(i) = i {
                if let Some(old) = rules.get_mut(i) {
                    rule.id = old.id.clone();
                    rule.enabled = old.enabled;
                    *old = rule;
                } else {
                    return;
                }
            } else {
                rules.push(rule);
            }
            if let Err(e) = danmaku::compile_rules(&rules) {
                self.message.set(e.message());
                return;
            }
            self.sync_rules(Some(rules));
            editing.set(None);
            draft.set(String::new());
        };
        view()
            .gap(px(6.0))
            .child(text("屏蔽规则").text_color(text_color()))
            .child(dynamic(move || {
                if self.rules_busy.get() {
                    return text("正在同步规则…").text_color(muted()).into_element();
                }
                if !self.rules_ready.get() {
                    return button("读取实例过滤规则", Btn::Secondary, move || {
                        self.sync_rules(None)
                    });
                }
                view()
                    .gap(px(6.0))
                    .child(
                        input()
                            .h(px(32.0))
                            .bg(raised())
                            .text_color(text_color())
                            .placeholder("屏蔽词或正则表达式")
                            .value(move || draft.get())
                            .on_change(move |v: &str| draft.set(v.into()))
                            .on_submit(move |_: &str| save()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(4.0))
                            .child(button(
                                if regex.get() {
                                    "正则表达式"
                                } else {
                                    "普通关键词"
                                },
                                Btn::Secondary,
                                move || regex.set(!regex.get()),
                            ))
                            .child(button(
                                if editing.get().is_some() {
                                    "保存修改"
                                } else {
                                    "添加规则"
                                },
                                Btn::Secondary,
                                save,
                            )),
                    )
                    .children(self.rules.get().into_iter().enumerate().map(|(i, r)| {
                        view()
                            .gap(px(3.0))
                            .child(
                                text(r.keyword.clone())
                                    .text_color(text_color())
                                    .number_of_lines(1),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(4.0))
                                    .child(button(
                                        if r.enabled { "停用" } else { "启用" },
                                        Btn::Ghost,
                                        move || {
                                            let mut v = self.rules.get();
                                            v[i].enabled = !v[i].enabled;
                                            self.sync_rules(Some(v));
                                        },
                                    ))
                                    .child(button("编辑", Btn::Ghost, move || {
                                        draft.set(r.keyword.clone());
                                        regex.set(r.kind == "regex");
                                        editing.set(Some(i));
                                    }))
                                    .child(button("删除", Btn::Ghost, move || {
                                        let mut v = self.rules.get();
                                        v.remove(i);
                                        editing.set(None);
                                        self.sync_rules(Some(v));
                                    })),
                            )
                            .into_element()
                    }))
                    .into_element()
            }))
            .into_element()
    }
    fn auto_match(self) {
        let p = state::player().get_untracked();
        let episode = p.current_title();
        let title = p.trace.map(|t| t.title).unwrap_or_default();
        if !title.is_empty() {
            self.run(Action::Match(format!("{title} {episode}")));
        }
    }
    fn run(self, action: Action) {
        let owner = state::session().get_untracked();
        if !owner.connected() {
            self.message.set("连接实例后可从弹幕服务选取节目".into());
            return;
        }
        let token = state::player().get_untracked().load_token;
        let g = self.generation.get_untracked() + 1;
        self.generation.set(g);
        self.message.set("正在获取弹幕资料…".into());
        if matches!(&action, Action::Match(_) | Action::Search(_)) {
            self.animes.set(vec![]);
            self.episodes.set(vec![]);
        }
        let revision = self.cache.get_untracked().revision;
        self.lifecycle.run(|| {
            spawn(async move {
                let result = match action {
                    Action::Match(q) => danmaku::matched(&owner.base, &owner.token, &q)
                        .await
                        .map(ResultList::Episodes),
                    Action::Search(q) => danmaku::search(&owner.base, &owner.token, &q)
                        .await
                        .map(ResultList::Shows),
                    Action::Episodes(id) => danmaku::episodes(&owner.base, &owner.token, id)
                        .await
                        .map(ResultList::Episodes),
                    Action::Load(id) => {
                        if let Some(rows) = self.cache.get_untracked().get(id) {
                            Ok(ResultList::Comments(id, rows))
                        } else {
                            danmaku::comments(&owner.base, &owner.token, id)
                                .await
                                .map(|rows| ResultList::Comments(id, Rc::new(rows)))
                        }
                    }
                };
                if self.generation.get_untracked() != g
                    || state::session().get_untracked().generation != owner.generation
                    || state::player().get_untracked().load_token != token
                {
                    return;
                }
                match result {
                    Ok(ResultList::Shows(rows)) => {
                        self.message.set(format!("{} 个节目", rows.len()));
                        self.animes.set(rows);
                    }
                    Ok(ResultList::Episodes(rows)) => {
                        self.message.set(format!("{} 个匹配的剧集", rows.len()));
                        self.episodes.set(rows.clone());
                        if rows.len() == 1 {
                            self.run(Action::Load(rows[0].id));
                        }
                    }
                    Ok(ResultList::Comments(id, rows)) => {
                        if self.cache.get_untracked().revision == revision {
                            self.cache.update(|c| c.insert(id, rows.clone()));
                        }
                        self.message.set(format!("已加载 {} 条弹幕", rows.len()));
                        self.data.set(rows);
                        if state::settings().get_untracked().comments.preload {
                            self.preload_next();
                        }
                        self.enabled.set(true);
                    }
                    Err(e) => self.message.set(e.message()),
                }
            })
        });
    }
    fn preload_next(self) {
        let p = state::player().get_untracked();
        let Some(next) = p.adjacent(true).and_then(|i| p.queue.get(i)) else {
            return;
        };
        let Some(trace) = p.trace else { return };
        let title = format!("{} {}", trace.title, next.title);
        let owner = state::session().get_untracked();
        let revision = self.cache.get_untracked().revision;
        let token = p.load_token;
        let valid = move || {
            self.cache.get_untracked().revision == revision
                && state::session().get_untracked().generation == owner.generation
                && state::player().get_untracked().load_token == token
                && state::settings().get_untracked().comments.preload
        };
        self.lifecycle.run(|| {
            spawn(async move {
                if let Ok(matches) = danmaku::matched(&owner.base, &owner.token, &title).await
                    && let [choice] = matches.as_slice()
                    && valid()
                    && self.cache.get_untracked().get(choice.id).is_none()
                    && let Ok(rows) = danmaku::comments(&owner.base, &owner.token, choice.id).await
                    && valid()
                {
                    self.cache.update(|c| c.insert(choice.id, Rc::new(rows)));
                }
            })
        });
    }

    fn heatmap(self) -> AnyElement {
        let duration = computed(|| state::player().get().duration.floor() as u64);
        dynamic(move || {
            let duration = duration.get() as f64;
            let rows = self.visible_data.get();
            if state::settings().get().comments.hide_heatmap || duration < 1.0 || rows.is_empty() {
                return view().into_element();
            }
            let mut bins = [0usize; 12];
            for row in rows.iter().filter(|r| r.at < duration) {
                bins[((row.at / duration * 12.0) as usize).min(11)] += 1;
            }
            let max = *bins.iter().max().unwrap_or(&1);
            view()
                .gap(px(4.0))
                .child(text("弹幕分布 · 选择时段跳转").text_color(muted()))
                .child(view().flex_row().gap(px(2.0)).items_end().children(
                    bins.into_iter().enumerate().map(move |(i, amount)| {
                        let at = duration * i as f64 / 12.0;
                        let label = format!("{} · {amount} 条", crate::model::format_time(at));
                        view()
                            .flex_1()
                            .h(px(36.0))
                            .justify_end()
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label(label)
                            .bg(raised())
                            .hover(|s| s.bg(hover()))
                            .on_press(move || {
                                self.video.seek(at);
                                state::set_position_after_seek(at);
                            })
                            .child(
                                view()
                                    .w_full()
                                    .h(px(2.0 + 30.0 * amount as f32 / max.max(1) as f32))
                                    .bg(if amount == 0 { border() } else { accent() }),
                            )
                            .into_element()
                    }),
                ))
                .into_element()
        })
    }
    pub fn controls(self) -> AnyElement {
        let search = move || {
            let q = self.draft.get_untracked();
            if !q.trim().is_empty() {
                self.run(Action::Search(q));
            }
        };
        view()
            .gap(px(8.0))
            .child(
                text("弹幕")
                    .text_color(text_color())
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                input()
                    .value(move || self.draft.get())
                    .on_change(move |s: &str| self.draft.set(s.into()))
                    .on_submit(move |_: &str| search())
                    .h(px(34.0))
                    .px(px(8.0))
                    .bg(raised())
                    .text_color(text_color())
                    .placeholder("节目名称")
                    .focus_visible(keyboard_focus),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(button("自动匹配", Btn::Secondary, move || {
                        self.auto_match()
                    }))
                    .child(button("搜索节目", Btn::Secondary, search)),
            )
            .child(text(move || self.message.get()).text_color(muted()))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(self.animes.get().into_iter().map(|s| {
                        button(s.title, Btn::Ghost, move || {
                            self.run(Action::Episodes(s.id))
                        })
                    }))
                    .into_element()
            }))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(self.episodes.get().into_iter().map(|s| {
                        button(s.title, Btn::Secondary, move || {
                            self.run(Action::Load(s.id))
                        })
                    }))
                    .into_element()
            }))
            .child(dynamic(move || {
                let prefs = state::settings().get().comments;
                let enabled = self.enabled.get();
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(button(
                        if enabled {
                            "关闭弹幕"
                        } else {
                            "开启弹幕"
                        },
                        if enabled {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || {
                            self.enabled.set(!enabled);
                            if !enabled && self.data.get_untracked().is_empty() {
                                self.auto_match();
                            } else if enabled {
                                self.generation.set(self.generation.get_untracked() + 1);
                            }
                        },
                    ))
                    .child(button(
                        format!("字号 {}", prefs.size),
                        Btn::Secondary,
                        || {
                            state::update_settings(|s| {
                                s.comments.size = match s.comments.size {
                                    18 => 22,
                                    22 => 26,
                                    _ => 18,
                                }
                            })
                        },
                    ))
                    .child(button(
                        format!("不透明度 {:.0}%", prefs.opacity * 100.0),
                        Btn::Secondary,
                        || {
                            state::update_settings(|s| {
                                s.comments.opacity = if s.comments.opacity >= 0.99 {
                                    0.55
                                } else if s.comments.opacity < 0.8 {
                                    0.85
                                } else {
                                    1.0
                                }
                            })
                        },
                    ))
                    .child(button(
                        format!("停留 {} 秒", prefs.seconds),
                        Btn::Secondary,
                        || {
                            state::update_settings(|s| {
                                s.comments.seconds = match s.comments.seconds {
                                    7 => 10,
                                    10 => 4,
                                    _ => 7,
                                }
                            })
                        },
                    ))
                    .child(button(
                        format!("区域 {} 行", prefs.lanes),
                        Btn::Secondary,
                        || {
                            state::update_settings(|s| {
                                s.comments.lanes = match s.comments.lanes {
                                    4 => 8,
                                    8 => 2,
                                    _ => 4,
                                }
                            })
                        },
                    ))
                    .child(button(
                        format!("最多 {} 条", prefs.max_count),
                        Btn::Secondary,
                        || {
                            state::update_settings(|s| {
                                s.comments.max_count = match s.comments.max_count {
                                    12 => 24,
                                    24 => 6,
                                    _ => 12,
                                }
                            })
                        },
                    ))
                    .child(button(
                        "滚动",
                        if prefs.scroll {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        || state::update_settings(|s| s.comments.scroll = !s.comments.scroll),
                    ))
                    .child(button(
                        "顶部",
                        if prefs.top {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        || state::update_settings(|s| s.comments.top = !s.comments.top),
                    ))
                    .child(button(
                        "底部",
                        if prefs.bottom {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        || state::update_settings(|s| s.comments.bottom = !s.comments.bottom),
                    ))
                    .child(button(
                        "转简体",
                        if prefs.simplify {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        || state::update_settings(|s| s.comments.simplify = !s.comments.simplify),
                    ))
                    .into_element()
            }))
            .child(self.heatmap())
            .child(dynamic(move || {
                let cache = self.cache.get();
                let pre = state::settings().get().comments.preload;
                view()
                    .gap(px(5.0))
                    .child(
                        text(format!(
                            "本次播放缓存 · {} 集 · {:.1} MiB",
                            cache.entries.len(),
                            cache.bytes as f64 / 1048576.0
                        ))
                        .text_color(muted()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap(px(5.0))
                            .child(button("清理缓存", Btn::Secondary, move || {
                                self.cache.set(CommentCache {
                                    revision: self.cache.get_untracked().revision + 1,
                                    ..Default::default()
                                });
                            }))
                            .child(button(
                                if pre {
                                    "关闭下集预载"
                                } else {
                                    "开启下集预载"
                                },
                                Btn::Secondary,
                                move || {
                                    state::update_settings(|s| s.comments.preload = !pre);
                                    if !pre && self.enabled.get_untracked() {
                                        self.preload_next();
                                    }
                                },
                            )),
                    )
                    .into_element()
            }))
            .child(self.editor())
            .into_element()
    }
    pub fn overlay(self) -> AnyElement {
        let width = signal(1.0_f32);
        view()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
            .child(dynamic(move || {
                if !self.enabled.get() {
                    return view().into_element();
                }
                let p = state::player().get();
                if p.phase != state::PlayPhase::Ready {
                    return view().into_element();
                }
                let prefs = state::settings().get().comments;
                let data = self.visible_data.get();
                let rules = self.compiled.get();
                let seconds = f64::from(prefs.seconds.clamp(1, 20));
                let start = data.partition_point(|c| c.at <= p.position - seconds);
                let end = data.partition_point(|c| c.at <= p.position);
                let width = width.get();
                let size = f32::from(prefs.size.clamp(12, 36));
                let lanes = usize::from(prefs.lanes.clamp(1, 10));
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .children(
                        data[start..end]
                            .iter()
                            .enumerate()
                            .filter(|(_, c)| !rules.is_match(&c.message))
                            .filter(|(_, c)| match c.mode {
                                4 => prefs.bottom,
                                5 => prefs.top,
                                _ => prefs.scroll,
                            })
                            .rev()
                            .take(usize::from(prefs.max_count.clamp(1, 32)))
                            .map(|(i, c)| {
                                let age = ((p.position - c.at) / seconds) as f32;
                                let len = c.message.chars().count() as f32 * size;
                                let x = if matches!(c.mode, 4 | 5) {
                                    ((width - len) * 0.5).max(0.0)
                                } else {
                                    width - age * (width + len)
                                };
                                let edge = 10.0 + ((start + i) % lanes) as f32 * (size + 4.0);
                                let item = view()
                                    .absolute()
                                    .left(px(x))
                                    .pointer_events(PointerEvents::None)
                                    .bg(alpha(0, 0.55))
                                    .opacity(prefs.opacity.clamp(0.1, 1.0));
                                let item = if c.mode == 4 {
                                    item.bottom(px(edge + 40.0))
                                } else {
                                    item.top(px(edge))
                                };
                                item.child(
                                    text(if prefs.simplify {
                                        crate::result_filter::simplified(&c.message)
                                    } else {
                                        c.message.clone()
                                    })
                                    .text_size(px(size))
                                    .text_color(rgb(c.color))
                                    .number_of_lines(1),
                                )
                                .into_element()
                            }),
                    )
                    .into_element()
            }))
            .into_element()
    }
}
