use super::*;
use crate::{
    admin::User,
    admin_access::{self, Directory, Group},
};

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    SaveGroup,
    DeleteGroup,
    AssignGroups,
    AssignSources,
}
#[derive(Clone, Copy)]
struct Editor {
    owner: Owner,
    directory: Signal<Option<Directory>>,
    account: Signal<Option<User>>,
    target: Stored<Option<String>>,
    original: Signal<Option<Group>>,
    name: Signal<String>,
    sources: Signal<Vec<String>>,
    groups: Signal<Vec<String>>,
    permissions: Signal<Vec<String>>,
    busy: Signal<bool>,
    confirm: Signal<Option<Operation>>,
    note: Signal<String>,
}

impl Editor {
    fn select(self, group: Option<Group>) {
        let value = group.clone().unwrap_or_default();
        self.original.set(group);
        self.name.set(value.name);
        self.sources.set(value.enabled_apis);
        self.permissions.set(value.permissions);
        self.confirm.set(None);
    }
    fn apply_user(self, u: User) {
        self.sources.set(u.enabled_apis.clone());
        self.groups.set(u.tags.clone());
        self.account.set(Some(u));
    }
    fn refresh(self) {
        if self.busy.get_untracked() {
            return;
        }
        let s = state::session().get_untracked();
        let target = self.target.get();
        self.busy.set(true);
        self.confirm.set(None);
        self.owner.run(|| {
            spawn(async move {
                let result = async {
                    let directory = admin_access::directory(&s.base, &s.token).await?;
                    let user = match target {
                        Some(name) => Some(admin_access::user(&s.base, &s.token, &name).await?),
                        None => None,
                    };
                    Ok::<_, crate::api_transport::ApiError>((directory, user))
                }
                .await;
                if s.generation != state::session().get_untracked().generation {
                    return;
                }
                self.busy.set(false);
                match result {
                    Ok((directory, user)) => {
                        let active = self.original.get_untracked().and_then(|old| {
                            directory
                                .groups
                                .iter()
                                .find(|g| g.name == old.name)
                                .cloned()
                        });
                        self.directory.set(Some(directory));
                        self.select(active);
                        if let Some(u) = user {
                            self.apply_user(u);
                        }
                        self.note.set("已读取当前实例权限".into());
                    }
                    Err(e) => self.note.set(e.message()),
                }
            })
        });
    }
    fn save(self, op: Operation) {
        if self.busy.get_untracked() || self.confirm.get_untracked() != Some(op) {
            return;
        }
        self.busy.set(true);
        self.confirm.set(None);
        let s = state::session().get_untracked();
        let original = self.original.get_untracked();
        let user = self.account.get_untracked();
        let draft = Group {
            name: self.name.get_untracked().trim().into(),
            enabled_apis: self.sources.get_untracked(),
            permissions: self.permissions.get_untracked(),
        };
        let groups = self.groups.get_untracked();
        self.owner.run(|| {
            spawn(async move {
                let reply = match op {
                    Operation::SaveGroup | Operation::DeleteGroup => admin_access::change_group(
                        &s.base,
                        &s.token,
                        original.as_ref(),
                        &draft,
                        op == Operation::DeleteGroup,
                    )
                    .await
                    .map(|d| (Some(d), None)),
                    Operation::AssignSources | Operation::AssignGroups => match user {
                        Some(u) => admin_access::assign(
                            &s.base,
                            &s.token,
                            &u,
                            op == Operation::AssignGroups,
                            if op == Operation::AssignGroups {
                                &groups
                            } else {
                                &draft.enabled_apis
                            },
                        )
                        .await
                        .map(|u| (None, Some(u))),
                        None => Err(crate::api_transport::ApiError::Forbidden),
                    },
                };
                if s.generation != state::session().get_untracked().generation {
                    return;
                }
                self.busy.set(false);
                match reply {
                    Ok((d, u)) => {
                        if let Some(d) = d {
                            self.directory.set(Some(d));
                            self.select((op != Operation::DeleteGroup).then_some(draft));
                        }
                        if let Some(u) = u {
                            // Committing one section preserves edits in the other section.
                            if op == Operation::AssignGroups {
                                self.groups.set(u.tags.clone());
                            } else {
                                self.sources.set(u.enabled_apis.clone());
                            }
                            self.account.set(Some(u));
                        }
                        self.note.set("已保存并核对实例回读".into());
                    }
                    Err(e) => self.note.set(e.message()),
                }
            })
        });
    }
    fn choices(self, data: Vec<(String, String)>, selected: Signal<Vec<String>>) -> AnyElement {
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .children(data.into_iter().map(|(key, label)| {
                dynamic(move || {
                    let on = selected.get().contains(&key);
                    let key = key.clone();
                    button_enabled(
                        label.clone(),
                        if on { Btn::Primary } else { Btn::Secondary },
                        move || self.busy.get(),
                        move || {
                            self.confirm.set(None);
                            selected.update(|all| {
                                if all.contains(&key) {
                                    all.retain(|v| v != &key);
                                } else {
                                    all.push(key.clone());
                                }
                            });
                        },
                    )
                })
            }))
            .into_element()
    }
    fn action(self, name: &str, op: Operation) -> AnyElement {
        button_enabled(
            name.to_owned(),
            Btn::Secondary,
            move || self.busy.get(),
            move || self.confirm.set(Some(op)),
        )
    }
    fn body(self, d: Directory) -> AnyElement {
        let editing_user = self.target.get().is_some();
        let mut v = view().gap(px(8.0));
        if editing_user {
            v = v
                .child(field_label("所属用户组"))
                .child(
                    self.choices(
                        d.groups
                            .iter()
                            .map(|g| (g.name.clone(), g.name.clone()))
                            .collect(),
                        self.groups,
                    ),
                )
                .child(self.action("保存所属用户组", Operation::AssignGroups));
        } else {
            v = v
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(button("新建组", Btn::Secondary, move || {
                            self.select(None)
                        }))
                        .children(d.groups.into_iter().map(|g| {
                            button(g.name.clone(), Btn::Secondary, move || {
                                self.select(Some(g.clone()))
                            })
                        })),
                )
                .child(dynamic(move || {
                    if let Some(g) = self.original.get() {
                        field_label(format!("编辑用户组 · {}", g.name))
                    } else {
                        field(
                            "新组名称",
                            self.name,
                            "组名称",
                            false,
                            move |_| self.confirm.set(None),
                            || {},
                        )
                    }
                }))
                .child(field_label("功能权限"))
                .child(
                    self.choices(
                        [
                            ("ai_ask", "AI 问片"),
                            ("live", "电视直播"),
                            ("web_live", "网络直播"),
                            ("magnet_search", "动漫资源"),
                        ]
                        .into_iter()
                        .map(|(k, v)| (k.into(), v.into()))
                        .collect(),
                        self.permissions,
                    ),
                );
        }
        v = v
            .child(field_label("片源权限"))
            .child(
                text("个人片源留空时继承用户组；各组片源合并仍为空时，实例允许访问全部有效片源。")
                    .text_color(muted()),
            )
            .child(self.choices(d.sources, self.sources));
        if editing_user {
            v = v.child(self.action("保存个人片源", Operation::AssignSources));
        } else {
            v = v
                .child(self.action("保存用户组", Operation::SaveGroup))
                .child(dynamic(move || {
                    if self.original.get().is_some() {
                        self.action("删除用户组", Operation::DeleteGroup)
                    } else {
                        view().into_element()
                    }
                }));
        }
        v.into_element()
    }
}
fn batch_editor(e: Editor) -> AnyElement {
    let names = signal(String::new());
    let groups = signal(Vec::<String>::new());
    let preview = signal(None::<(Vec<User>, Vec<String>)>);
    let note = signal(String::new());
    let run = move |save: bool| {
        if e.busy.get_untracked() {
            return;
        }
        let input = names.get_untracked();
        let target_names = input
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，'))
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect::<Vec<_>>();
        let tags = groups.get_untracked();
        let snapshot = preview.get_untracked();
        let owner = state::session().get_untracked();
        e.busy.set(true);
        e.owner.run(|| {
            spawn(async move {
                let result = async {
                    if save {
                        let (rows, chosen) = snapshot.ok_or_else(|| {
                            crate::api_transport::ApiError::BadResponse("请先预览名单".into())
                        })?;
                        if chosen != tags {
                            return Err(crate::api_transport::ApiError::BadResponse(
                                "目标组已改变，请重新预览".into(),
                            ));
                        }
                        admin_access::assign_batch(&owner.base, &owner.token, &rows, &tags).await?;
                        Ok(None)
                    } else {
                        Ok(Some((
                            admin_access::batch_members(&owner.base, &owner.token, &target_names)
                                .await?,
                            tags,
                        )))
                    }
                }
                .await;
                if owner.generation != state::session().get_untracked().generation {
                    return;
                }
                e.busy.set(false);
                if !save && names.get_untracked() != input {
                    preview.set(None);
                    return;
                }
                match result {
                    Ok(rows) => {
                        preview.set(rows);
                        note.set(
                            if save {
                                "已逐个回读，成员组已更新"
                            } else {
                                "请核对每个账号的旧组"
                            }
                            .into(),
                        );
                    }
                    Err(err) => {
                        preview.set(None);
                        note.set(err.message());
                    }
                }
            })
        });
    };
    view()
        .gap(px(6.0))
        .child(field(
            "批量分配用户组",
            names,
            "输入账号，多个账号用空格或逗号分隔",
            false,
            move |_| preview.set(None),
            move || run(false),
        ))
        .child(dynamic(move || {
            let entries = e
                .directory
                .get()
                .unwrap_or_default()
                .groups
                .into_iter()
                .map(|g| (g.name.clone(), g.name))
                .collect();
            e.choices(entries, groups)
        }))
        .child(button_enabled(
            "预览批量变更",
            Btn::Secondary,
            move || e.busy.get() || names.get().trim().is_empty(),
            move || run(false),
        ))
        .child(text(move || note.get()).text_color(muted()))
        .child(dynamic(move || {
            let Some((rows, chosen)) = preview.get().filter(|(_, g)| g == &groups.get()) else {
                return view().into_element();
            };
            view()
                .gap(px(4.0))
                .child(
                    text(if chosen.is_empty() {
                        "将移除下列账号的全部组".into()
                    } else {
                        format!("将下列账号的组替换为 {}", chosen.join("、"))
                    })
                    .text_color(text_color()),
                )
                .children(rows.into_iter().map(|u| {
                    text(format!(
                        "{} · {} · 原组 {}",
                        u.username,
                        u.role,
                        if u.tags.is_empty() {
                            "无".into()
                        } else {
                            u.tags.join("、")
                        }
                    ))
                    .text_color(muted())
                }))
                .child(button_enabled(
                    "确认批量替换",
                    Btn::Primary,
                    move || e.busy.get(),
                    move || run(true),
                ))
                .child(button("取消", Btn::Ghost, move || preview.set(None)))
                .into_element()
        }))
        .into_element()
}
pub fn page(target: Option<String>) -> AnyElement {
    let batch = target.is_none();
    let title = target
        .as_deref()
        .map(|n| format!("账号权限 · {n}"))
        .unwrap_or_else(|| "用户组权限".into());
    let e = Editor {
        owner: Owner::current(),
        target: stored(target),
        directory: signal(None),
        account: signal(None),
        original: signal(None),
        name: signal(String::new()),
        sources: signal(Vec::new()),
        groups: signal(Vec::new()),
        permissions: signal(Vec::new()),
        busy: signal(false),
        confirm: signal(None),
        note: signal(String::new()),
    };
    e.refresh();
    page_scroll(
        view()
            .gap(px(10.0))
            .child(page_head(
                title,
                "选择片源和功能后按对应区块保存。",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(button_enabled(
                "重新读取实例权限",
                Btn::Secondary,
                move || e.busy.get(),
                move || e.refresh(),
            ))
            .child(text(move || e.note.get()).text_color(muted()))
            .children(batch.then(|| batch_editor(e)))
            .child(dynamic(move || {
                e.directory
                    .get()
                    .map(|d| e.body(d))
                    .unwrap_or_else(|| view().into_element())
            }))
            .child(dynamic(move || match e.confirm.get() {
                Some(op) => view()
                    .gap(px(5.0))
                    .child(text(if op == Operation::DeleteGroup {
                        "删除后该组也会从所有成员账号移除。"
                    } else {
                        "确认将所选权限写入此实例？"
                    }))
                    .child(button("确认", Btn::Primary, move || e.save(op)))
                    .child(button("取消", Btn::Ghost, move || e.confirm.set(None)))
                    .into_element(),
                None => view().into_element(),
            })),
    )
}
