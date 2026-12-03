use super::*;
use crate::admin_catalog::{self, Kind, value};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
struct Catalog {
    lifecycle: Owner,
    kind: Signal<Kind>,
    rows: Signal<Vec<Value>>,
    busy: Signal<bool>,
    message: Signal<String>,
    action: Signal<String>,
    index: Signal<Option<usize>>,
    draft: Signal<Value>,
    marked: Signal<Vec<String>>,
    batch: Signal<String>,
    receipt: Signal<String>,
}
impl Catalog {
    fn apply_batch(self) {
        if self.busy.get_untracked() || self.kind.get_untracked() != Kind::Source {
            return;
        }
        let op = self.batch.get_untracked();
        if !matches!(op.as_str(), "enable" | "disable" | "delete") {
            return;
        }
        let marked = self.marked.get_untracked();
        let rows = self.rows.get_untracked();
        if marked.is_empty() {
            return;
        }
        let session = state::session().get_untracked();
        self.busy.set(true);
        self.batch.set(String::new());
        self.action.set(String::new());
        self.receipt.set(String::new());
        self.lifecycle.run(|| {
            spawn(async move {
                let mut done = Vec::new();
                for key in marked {
                    if state::session().get_untracked().generation != session.generation {
                        return;
                    }
                    let Some(i) = rows.iter().position(|r| value(r, "key") == key) else {
                        continue;
                    };
                    let outcome = admin_catalog::change(
                        &session.base,
                        &session.token,
                        Kind::Source,
                        &rows,
                        Some(i),
                        &op,
                        &Value::Null,
                    )
                    .await;
                    let text = match outcome {
                        Ok(()) => {
                            done.push(key.clone());
                            "已确认".into()
                        }
                        Err(err) => err.message(),
                    };
                    self.receipt.update(|s| {
                        s.push_str(&format!("{} · {text}\n", value(&rows[i], "name")));
                    });
                }
                if state::session().get_untracked().generation != session.generation {
                    return;
                }
                self.marked.update(|v| v.retain(|key| !done.contains(key)));
                self.busy.set(false);
                self.load(false);
            })
        });
    }
    fn edit(self, index: Option<usize>, action: &str) {
        let row = index
            .and_then(|i| self.rows.get_untracked().get(i).cloned())
            .unwrap_or_else(|| json!({"platform":"bilibili","type":"movie","proxyMode":"full"}));
        self.index.set(index);
        self.draft.set(row);
        self.action.set(action.into());
    }
    fn load(self, write: bool) {
        if self.busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let kind = self.kind.get_untracked();
        let rows = self.rows.get_untracked();
        let op = self.action.get_untracked();
        let index = self.index.get_untracked();
        let draft = self.draft.get_untracked();
        self.busy.set(true);
        self.message.set(
            if write {
                "正在保存…"
            } else {
                "正在读取… "
            }
            .into(),
        );
        self.lifecycle.run(|| {
            spawn(async move {
                let mut changed = false;
                let result = async {
                    if write {
                        admin_catalog::change(
                            &owner.base,
                            &owner.token,
                            kind,
                            &rows,
                            index,
                            &op,
                            &draft,
                        )
                        .await?;
                        changed = true;
                    }
                    admin_catalog::list(&owner.base, &owner.token, kind).await
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                self.busy.set(false);
                if changed {
                    self.action.set(String::new());
                }
                match result {
                    Ok(rows) => {
                        self.message.set(format!("共 {} 项", rows.len()));
                        self.rows.set(rows);
                        self.action.set(String::new());
                    }
                    Err(e) => self.message.set(if changed {
                        format!("变更已确认，读取新清单失败 · {}", e.message())
                    } else {
                        e.message()
                    }),
                }
            })
        });
    }
}
fn label(op: &str) -> &'static str {
    match op {
        "add" => "新增",
        "edit" => "编辑",
        "enable" => "启用",
        "disable" => "停用",
        "delete" => "删除",
        "up" => "上移",
        "down" => "下移",
        "set_proxy_mode" => "线路模式",
        "update_weight" => "调整权重",
        "toggle_special_source" => "切换特殊来源",
        "toggle_client_ad" => "切换客户端去广告来源",
        "toggle_proxy_mode" => "切换代理",
        _ => "操作",
    }
}
pub fn page() -> AnyElement {
    let c = Catalog {
        lifecycle: Owner::current(),
        kind: signal(Kind::Source),
        rows: signal(vec![]),
        busy: signal(false),
        message: signal(String::new()),
        action: signal(String::new()),
        index: signal(None),
        draft: signal(Value::Null),
        marked: signal(vec![]),
        batch: signal(String::new()),
        receipt: signal(String::new()),
    };
    c.load(false);
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "实例目录",
                "管理已连接实例的片源、直播和片库分类",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(Kind::ALL.into_iter().map(|k| {
                        button_enabled(
                            k.name(),
                            if c.kind.get() == k {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || c.busy.get(),
                            move || {
                                c.kind.set(k);
                                c.receipt.set(String::new());
                                c.batch.set(String::new());
                                c.marked.set(vec![]);
                                c.rows.set(vec![]);
                                c.action.set(String::new());
                                c.load(false);
                            },
                        )
                    }))
                    .into_element()
            }))
            .child(
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .child(button_enabled(
                        "刷新",
                        Btn::Secondary,
                        move || c.busy.get(),
                        move || c.load(false),
                    ))
                    .child(button_enabled(
                        "新增",
                        Btn::Secondary,
                        move || c.busy.get(),
                        move || c.edit(None, "add"),
                    )),
            )
            .child(dynamic(move || live_options_panel(c, c.kind.get())))
            .child(dynamic(move || {
                let n = c.marked.get().len();
                if c.kind.get() != Kind::Source || n == 0 {
                    return view().into_element();
                }
                let requested = c.batch.get();
                let mut bar = view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(5.0))
                    .child(text(format!("已选 {n} 个片源")).text_color(muted()));
                for (op, name) in [
                    ("enable", "批量启用"),
                    ("disable", "批量停用"),
                    ("delete", "批量删除"),
                ] {
                    bar = bar.child(button_enabled(
                        name,
                        Btn::Secondary,
                        move || c.busy.get(),
                        move || c.batch.set(op.into()),
                    ));
                }
                if !requested.is_empty() {
                    bar = bar.child(button_enabled(
                        format!("确认{} {n} 项", label(&requested)),
                        Btn::Danger,
                        move || c.busy.get(),
                        move || c.apply_batch(),
                    ));
                }
                bar.child(button_enabled(
                    "清除选择",
                    Btn::Ghost,
                    move || c.busy.get(),
                    move || {
                        c.batch.set(String::new());
                        c.marked.set(vec![]);
                    },
                ))
                .into_element()
            }))
            .child(text(move || c.receipt.get()).text_color(muted()))
            .child(text(move || c.message.get()).text_color(muted()))
            .child(dynamic(move || {
                let op = c.action.get();
                if op.is_empty() {
                    return view().into_element();
                }
                let k = c.kind.get_untracked();
                let row = c.draft.get_untracked();
                let mut body = view()
                    .p(px(12.0))
                    .gap(px(7.0))
                    .rounded(px(RADIUS_CARD))
                    .bg(surface())
                    .child(
                        text(format!(
                            "{}{} · {}",
                            label(&op),
                            k.name(),
                            value(&row, "name")
                        ))
                        .text_color(text_color()),
                    );
                if matches!(
                    op.as_str(),
                    "add" | "edit" | "set_proxy_mode" | "update_weight"
                ) {
                    let fields = if op == "update_weight" {
                        &[("weight", "权重（0–100）")][..]
                    } else if op == "set_proxy_mode" {
                        &[("proxyMode", "代理模式")][..]
                    } else {
                        k.fields()
                    };
                    for &(key, name) in fields {
                        if op == "edit" && key == "key" {
                            continue;
                        }
                        let options: &[(&str, &str)] = match key {
                            "platform" => &[
                                ("bilibili", "哔哩哔哩"),
                                ("huya", "虎牙"),
                                ("douyin", "抖音"),
                            ],
                            "type" => &[("movie", "电影"), ("tv", "剧集")],
                            "proxyMode" => &[
                                ("full", "全部代理"),
                                ("m3u8-only", "清单代理"),
                                ("direct", "直连"),
                            ],
                            _ => &[],
                        };
                        if options.is_empty() {
                            body = body.child(field(
                                name,
                                signal(if key == "weight" {
                                    row[key].as_u64().unwrap_or(0).to_string()
                                } else {
                                    value(&row, key).to_owned()
                                }),
                                "",
                                false,
                                move |s| c.draft.update(|r| r[key] = json!(s)),
                                || {},
                            ));
                        } else {
                            body = body.child(text(name).text_color(muted())).child(dynamic(
                                move || {
                                    view()
                                        .flex_row()
                                        .gap(px(4.0))
                                        .children(options.iter().map(|&(v, l)| {
                                            button(
                                                l,
                                                if c.draft.get()[key] == v {
                                                    Btn::Primary
                                                } else {
                                                    Btn::Secondary
                                                },
                                                move || c.draft.update(|r| r[key] = json!(v)),
                                            )
                                        }))
                                        .into_element()
                                },
                            ));
                        }
                    }
                }
                body.child(
                    view()
                        .flex_row()
                        .gap(px(6.0))
                        .child(button_enabled(
                            format!("确认{}", label(&op)),
                            if op == "delete" {
                                Btn::Danger
                            } else {
                                Btn::Primary
                            },
                            move || c.busy.get(),
                            move || c.load(true),
                        ))
                        .child(button_enabled(
                            "取消",
                            Btn::Ghost,
                            move || c.busy.get(),
                            move || c.action.set(String::new()),
                        )),
                )
                .into_element()
            }))
            .child(dynamic(move || {
                let rows = c.rows.get();
                let kind = c.kind.get();
                let n = rows.len();
                view()
                    .gap(px(7.0))
                    .children(rows.into_iter().enumerate().map(|(i, row)| {
                        let disabled = row["disabled"] == true;
                        let custom = row["from"] != "config";
                        let key = value(&row, "key").to_owned();
                        let marked = c.marked.get().contains(&key);
                        let mut ops = vec![if disabled { "enable" } else { "disable" }];
                        if custom && kind != Kind::Category {
                            ops.push("edit");
                        }
                        if i > 0 {
                            ops.push("up");
                        }
                        if i + 1 < n {
                            ops.push("down");
                        }
                        if kind == Kind::Source {
                            ops.extend([
                                "toggle_proxy_mode",
                                "update_weight",
                                "toggle_special_source",
                                "toggle_client_ad",
                            ]);
                        }
                        if kind == Kind::Live {
                            ops.push("set_proxy_mode");
                        }
                        if custom {
                            ops.push("delete");
                        }
                        view()
                            .gap(px(6.0))
                            .children((kind == Kind::Source).then(|| {
                                button_enabled(
                                    if marked { "已选择" } else { "选择此源" },
                                    if marked { Btn::Primary } else { Btn::Ghost },
                                    move || c.busy.get(),
                                    move || {
                                        c.batch.set(String::new());
                                        c.marked.update(|v| {
                                            if v.contains(&key) {
                                                v.retain(|k| k != &key)
                                            } else {
                                                v.push(key.clone())
                                            }
                                        });
                                    },
                                )
                            }))
                            .p(px(10.0))
                            .bg(surface())
                            .rounded(px(RADIUS_CARD))
                            .child(
                                text(format!(
                                    "{} · {}",
                                    value(&row, "name"),
                                    if disabled { "已停用" } else { "已启用" }
                                ))
                                .text_color(text_color()),
                            )
                            .child(
                                text(if kind == Kind::Source {
                                    format!(
                                        "{} · 权重 {} · {} · {} · {}",
                                        value(&row, "key"),
                                        row["weight"]
                                            .as_u64()
                                            .map(|n| n.to_string())
                                            .unwrap_or_else(|| "默认".into()),
                                        if row["proxyMode"] == true {
                                            "代理"
                                        } else {
                                            "直连"
                                        },
                                        if row["nativeSpecial"] == true {
                                            "特殊来源"
                                        } else {
                                            "普通来源"
                                        },
                                        if row["nativeClientAd"] == true {
                                            "已列入客户端去广告"
                                        } else {
                                            "未列入客户端去广告"
                                        }
                                    )
                                } else if kind == Kind::Category {
                                    format!("{} · {}", value(&row, "type"), value(&row, "query"))
                                } else {
                                    value(&row, "key").to_owned()
                                })
                                .text_color(muted()),
                            )
                            .child(view().flex_row().flex_wrap().gap(px(4.0)).children(
                                ops.into_iter().map(|op| {
                                    button_enabled(
                                        label(op),
                                        Btn::Secondary,
                                        move || c.busy.get(),
                                        move || c.edit(Some(i), op),
                                    )
                                }),
                            ))
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}

fn live_options_panel(c: Catalog, kind: Kind) -> AnyElement {
    use admin_catalog::{LiveChange, LiveOptions};
    if !matches!(kind, Kind::Live | Kind::Room) {
        return view().into_element();
    }
    let snapshot = signal(None::<LiveOptions>);
    let hours = signal(String::new());
    let busy = signal(false);
    let status = signal(String::new());
    let lifecycle = Owner::current();
    let run = move |op: Option<LiveChange>| {
        if busy.get_untracked() {
            return;
        }
        let session = state::session().get_untracked();
        let old = snapshot.get_untracked();
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result = match (old, op) {
                    (Some(old), Some(op)) => {
                        admin_catalog::change_live_options(&session.base, &session.token, &old, op)
                            .await
                    }
                    _ => admin_catalog::live_options(&session.base, &session.token)
                        .await
                        .map(|o| (o, String::new())),
                };
                if session.generation != state::session().get_untracked().generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok((options, note)) => {
                        hours.set(options.interval.to_string());
                        snapshot.set(Some(options));
                        status.set(note);
                    }
                    Err(err) => status.set(err.message()),
                }
            })
        });
    };
    run(None);
    view()
        .gap(px(5.))
        .child(dynamic(move || {
            let Some(o) = snapshot.get() else {
                return button_enabled(
                    "读取直播设置",
                    Btn::Secondary,
                    move || busy.get(),
                    move || run(None),
                );
            };
            if kind == Kind::Room {
                return button_enabled(
                    if o.rooms {
                        "关闭网络直播入口"
                    } else {
                        "开启网络直播入口"
                    },
                    Btn::Secondary,
                    move || busy.get(),
                    move || run(Some(LiveChange::Rooms(!o.rooms))),
                );
            }
            view()
                .gap(px(4.))
                .child(field(
                    "电视源刷新周期（小时）",
                    hours,
                    "12",
                    false,
                    |_| {},
                    || {},
                ))
                .child(button_enabled(
                    "保存周期",
                    Btn::Secondary,
                    move || busy.get() || hours.get().parse::<u32>().unwrap_or(0) == 0,
                    move || {
                        if let Ok(n) = hours.get_untracked().parse() {
                            run(Some(LiveChange::Interval(n)));
                        }
                    },
                ))
                .child(button_enabled(
                    "立即刷新全部启用电视源",
                    Btn::Secondary,
                    move || busy.get() || c.busy.get(),
                    move || run(Some(LiveChange::Refresh)),
                ))
                .into_element()
        }))
        .child(text(move || status.get()).text_color(muted()))
        .into_element()
}
