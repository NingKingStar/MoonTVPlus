use super::*;
use crate::admin_document::{self, Document};

#[derive(Clone, Copy)]
struct Editor {
    owner: Owner,
    original: Signal<Option<Document>>,
    content: Signal<String>,
    url: Signal<String>,
    proxy: Signal<String>,
    auto: Signal<bool>,
    confirm: Signal<bool>,
    busy: Signal<bool>,
    status: Signal<String>,
    fetched: Signal<Option<String>>,
    latest: Signal<Option<Document>>,
}
impl Editor {
    fn run(self, action: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        let session = state::session().get_untracked();
        let original = self.original.get_untracked();
        let draft = Document {
            content: self.content.get_untracked(),
            url: self.url.get_untracked(),
            proxy: self.proxy.get_untracked(),
            automatic: self.auto.get_untracked(),
            ..Default::default()
        };
        self.busy.set(true);
        self.confirm.set(false);
        self.status.set("正在请求实例…".into());
        self.owner.run(|| {
            spawn(async move {
                let answer = match action {
                    "save" => match original {
                        Some(base) => {
                            admin_document::save(&session.base, &session.token, &base, &draft)
                                .await
                                .map(Some)
                        }
                        None => Err(crate::api_transport::ApiError::Forbidden),
                    },
                    "fetch" => admin_document::fetch(
                        &session.base,
                        &session.token,
                        &draft.url,
                        &draft.proxy,
                    )
                    .await
                    .map(|content| {
                        if state::session().get_untracked().generation == session.generation {
                            self.fetched.set(Some(content));
                        }
                        None
                    }),
                    _ => admin_document::load(&session.base, &session.token)
                        .await
                        .map(Some),
                };
                if state::session().get_untracked().generation != session.generation {
                    return;
                }
                self.busy.set(false);
                match answer {
                    Ok(Some(doc)) if action == "compare" => {
                        self.latest.set(Some(doc));
                        self.status
                            .set("已读取最新版；草稿保留。请比较后合并，再确认保存。".into());
                    }
                    Ok(Some(doc)) => {
                        self.latest.set(None);
                        self.original.set(Some(doc.clone()));
                        self.content.set(doc.content);
                        self.url.set(doc.url);
                        self.proxy.set(doc.proxy);
                        self.auto.set(doc.automatic);
                        self.fetched.set(None);
                        self.status.set(if action == "save" {
                            "已保存并重新读取".into()
                        } else {
                            "已读取实例当前配置".into()
                        });
                    }
                    Ok(None) => self.status.set("订阅内容已校验，可用其替换草稿。".into()),
                    Err(e) => self.status.set(e.message()),
                }
            })
        });
    }
}
pub fn page() -> AnyElement {
    let e = Editor {
        owner: Owner::current(),
        original: signal(None),
        content: signal(String::new()),
        url: signal(String::new()),
        proxy: signal(String::new()),
        auto: signal(false),
        confirm: signal(false),
        busy: signal(false),
        status: signal(String::new()),
        fetched: signal(None),
        latest: signal(None),
    };
    e.run("read");
    page_scroll(
        view()
            .gap(px(10.0))
            .child(page_head(
                "目录配置与订阅",
                "站长可编辑实例生成片源和分类目录所用的 JSON。",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(text(move || e.status.get()).text_color(muted()))
            .child(recovery_controls())
            .child(dynamic(move || {
                if e.busy.get() {
                    return text("请稍候…").text_color(muted()).into_element();
                }
                if e.original.get().is_none() {
                    return button("重试读取", Btn::Secondary, move || e.run("read"));
                }
                view()
                    .gap(px(8.0))
                    .child(
                        input()
                            .multiline(true)
                            .value(e.content)
                            .on_change(move |s: &str| {
                                e.confirm.set(false);
                                e.content.set(s.to_owned());
                            })
                            .h(px(270.0))
                            .bg(surface())
                            .text_color(text_color())
                            .p(px(10.0)),
                    )
                    .child(field(
                        "订阅 URL",
                        e.url,
                        "https://",
                        false,
                        move |_| {
                            e.confirm.set(false);
                            e.fetched.set(None);
                        },
                        || {},
                    ))
                    .child(field(
                        "订阅代理",
                        e.proxy,
                        "可留空",
                        false,
                        move |_| {
                            e.confirm.set(false);
                            e.fetched.set(None);
                        },
                        || {},
                    ))
                    .child(button(
                        if e.auto.get() {
                            "自动更新 · 开"
                        } else {
                            "自动更新 · 关"
                        },
                        Btn::Secondary,
                        move || {
                            e.confirm.set(false);
                            e.auto.update(|v| *v = !*v)
                        },
                    ))
                    .child(button("拉取并检查订阅", Btn::Secondary, move || {
                        e.run("fetch")
                    }))
                    .children(e.fetched.get().map(|v| {
                        button(
                            "使用订阅替换当前草稿",
                            Btn::Secondary,
                            move || {
                                e.content.set(v.clone());
                                e.fetched.set(None);
                                e.confirm.set(false);
                            },
                        )
                    }))
                    .child(button("查看实例最新版", Btn::Secondary, move || {
                        e.run("compare")
                    }))
                    .children(e.latest.get().map(|doc| {
                        let revision = stored(doc);
                        let current = revision.get();
                        view()
                            .gap(px(6.0))
                            .child(field_label("实例当前版本"))
                            .child(
                                text(current.content)
                                    .text_color(text_color())
                                    .selectable(true),
                            )
                            .child(
                                text(format!(
                                    "订阅 {} · 代理 {} · 自动更新 {}",
                                    current.url, current.proxy, current.automatic
                                ))
                                .text_color(muted()),
                            )
                            .child(button(
                                "以此版本为基准保留我的草稿",
                                Btn::Secondary,
                                move || {
                                    e.original.set(Some(revision.get()));
                                    e.latest.set(None);
                                    e.confirm.set(false);
                                },
                            ))
                    }))
                    .child(button("校验并保存", Btn::Primary, move || {
                        match admin_document::validate(&e.content.get_untracked()) {
                            Ok(()) => {
                                e.confirm.set(true);
                                e.status.set("保存将按当前配置重建实例目录。".into())
                            }
                            Err(err) => e.status.set(err.message()),
                        }
                    }))
                    .children(e.confirm.get().then(|| {
                        button("确认更新实例目录", Btn::Danger, move || {
                            e.run("save")
                        })
                    }))
                    .into_element()
            })),
    )
}

fn recovery_controls() -> AnyElement {
    use crate::admin_recovery::{self as recovery, Action};
    use nsh_core::storage::Storage;
    let pending = signal(None::<(Action, String)>);
    let busy = signal(false);
    let note = signal(String::new());
    let confirmation = signal(String::new());
    let owner = Owner::current();
    let session = state::session().get_untracked();
    let key = stored(format!("moontv.nsh.config-backup.{}", session.profile));
    let has_backup = signal(Storage::get_item(&key.get()).is_some());
    let run = move |action: Action, apply: bool| {
        if busy.get_untracked() {
            return;
        }
        let s = state::session().get_untracked();
        let draft = pending.get_untracked();
        if apply
            && (draft.as_ref().is_none_or(|(a, _)| *a != action)
                || confirmation.get_untracked() != action.label())
        {
            return;
        }
        busy.set(true);
        pending.set(None);
        confirmation.set(String::new());
        owner.run(|| {
            spawn(async move {
                let result = async {
                    if !apply {
                        if action == Action::Migrate {
                            return recovery::migration_preview(&s.base, &s.token)
                                .await
                                .map(Some);
                        }
                        return recovery::preview(&s.base, &s.token).await.map(Some);
                    }
                    let (_, fingerprint) = draft.unwrap();
                    let mut sealed = Storage::get_item(&key.get());
                    if matches!(action, Action::Reset | Action::Migrate) {
                        let data =
                            recovery::backup(&s.base, &s.token, &s.profile, &fingerprint).await?;
                        Storage::set_item(key.get(), data.clone()).map_err(|_| {
                            crate::api_transport::ApiError::BadResponse(
                                "本机空间不足，无法保存备份".into(),
                            )
                        })?;
                        has_backup.set(true);
                        sealed = Some(data);
                    }
                    recovery::execute(
                        &s.base,
                        &s.token,
                        &s.profile,
                        action,
                        &fingerprint,
                        sealed.as_deref(),
                    )
                    .await?;
                    Ok(None)
                }
                .await;
                if s.generation != state::session().get_untracked().generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(Some(v)) => {
                        pending.set(Some((action, v)));
                        note.set(String::new());
                    }
                    Ok(None) => note.set(format!("{}已获实例确认，已回读管理配置", action.label())),
                    Err(e) => note.set(e.message()),
                }
            })
        });
    };
    view().gap(px(6.)).child(field_label("站长配置恢复"))
        .child(text("重载会重新读取配置。重置会按实例初始配置重建；执行前在当前 Windows 账号下保存加密的管理配置副本。副本仅含管理配置。迁移旧账号会将旧清单转入实例账号库，执行前备份，完成后逐人核对角色与权限。").text_color(muted()))
        .child(dynamic(move||view().flex_row().flex_wrap().gap(px(6.)).children([Action::Reload,Action::Reset,Action::Restore,Action::Migrate].into_iter().filter(|a|*a!=Action::Restore||has_backup.get()).map(|a|button_enabled(a.label(),Btn::Secondary,move||busy.get(),move||run(a,false)))).into_element()))
        .child(dynamic(move||{
            let Some((action,_))=pending.get()else{return view().into_element()};
            view().gap(px(5.)).child(text(format!("目标实例 {}，输入「{}」确认。",state::session().get_untracked().base,action.label())).text_color(text_color()))
             .child(field("确认操作",confirmation,action.label(),false,|_|{},move||run(action,true)))
             .child(button_enabled("执行已确认操作",Btn::Danger,move||busy.get()||confirmation.get()!=action.label(),move||run(action,true)))
             .child(button("取消",Btn::Ghost,move||{pending.set(None);confirmation.set(String::new());})).into_element()
        })).child(text(move||note.get()).text_color(muted())).into_element()
}
