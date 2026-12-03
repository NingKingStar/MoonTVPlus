use super::*;
use crate::admin::{self, Users};
#[derive(Clone, Copy)]
struct Manager {
    lifecycle: Owner,
    query: Signal<String>,
    users: Signal<Users>,
    overview: Signal<admin::Overview>,
    busy: Signal<bool>,
    message: Signal<String>,
    target: Signal<String>,
    action: Signal<String>,
    password: Signal<String>,
}
fn action_label(action: &str) -> &'static str {
    match action {
        "add" => "新增账号",
        "changePassword" => "修改密码",
        "ban" => "封禁账号",
        "unban" => "解除封禁",
        "setAdmin" => "授予管理员",
        "cancelAdmin" => "撤销管理员",
        "deleteUser" => "删除账号",
        _ => "取消",
    }
}
impl Manager {
    fn load(self, page: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let query = self.query.get_untracked();
        self.busy.set(true);
        self.message.set("正在读取账号…".into());
        self.action.set(String::new());
        self.lifecycle.run(|| {
            spawn(async move {
                let result = admin::users(&owner.base, &owner.token, page, &query).await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                self.busy.set(false);
                match result {
                    Ok(rows) => {
                        self.users.set(rows);
                        self.message.set(String::new());
                    }
                    Err(e) => self.message.set(e.message()),
                }
            })
        });
    }
    fn select(self, action: &str, name: &str) {
        self.target.set(name.into());
        self.action.set(action.into());
        self.password.set(String::new());
    }
    fn confirm(self) {
        if self.busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let user = self.target.get_untracked();
        let action = self.action.get_untracked();
        let password = self.password.get_untracked();
        if user.trim().is_empty()
            || (matches!(action.as_str(), "add" | "changePassword") && password.is_empty())
        {
            self.message.set("请填写目标账号和所需密码".into());
            return;
        }
        self.busy.set(true);
        self.lifecycle.run(|| {
            spawn(async move {
                let reply =
                    admin::user_action(&owner.base, &owner.token, &action, &user, &password).await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                self.busy.set(false);
                match reply {
                    Ok(()) => {
                        self.select("", "");
                        self.load(1);
                        state::toast(
                            format!("已完成{} · {user}", action_label(&action)),
                            ToastTone::Success,
                        );
                    }
                    Err(e) => self.message.set(e.message()),
                }
            })
        });
    }
}
pub fn page() -> AnyElement {
    let owner = state::session().get_untracked();
    let m = Manager {
        lifecycle: Owner::current(),
        query: signal(String::new()),
        users: signal(Users::default()),
        overview: signal(Default::default()),
        busy: signal(false),
        message: signal(String::new()),
        target: signal(String::new()),
        action: signal(String::new()),
        password: signal(String::new()),
    };
    let init = move || {
        if m.busy.get_untracked() {
            return;
        }
        let session = state::session().get_untracked();
        m.busy.set(true);
        m.lifecycle.run(|| {
            spawn(async move {
                let reply = admin::overview(&session.base, &session.token).await;
                if state::session().get_untracked().generation != session.generation {
                    return;
                }
                m.busy.set(false);
                match reply {
                    Ok(info) => {
                        m.overview.set(info);
                        m.load(1);
                    }
                    Err(e) => m.message.set(e.message()),
                }
            })
        });
    };
    init();
    let self_name = stored(owner.username);
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "实例管理",
                "当前实例与账号",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(text(move || m.message.get()).text_color(muted()))
            .child(dynamic(move || {
                let info = m.overview.get();
                if info.role.is_empty() {
                    return button_enabled(
                        "重新读取管理权限",
                        Btn::Secondary,
                        move || m.busy.get(),
                        init,
                    );
                }
                let root = info.role == "owner";
                view()
                    .gap(px(9.0))
                    .child(
                        text(format!(
                            "{} · {} · {} 个片源 · {} 个直播源",
                            info.site,
                            if root { "站长" } else { "管理员" },
                            info.enabled_sources,
                            info.enabled_live
                        ))
                        .text_color(text_color()),
                    )
                    .children(root.then(|| {
                        button("目录配置与订阅", Btn::Secondary, || {
                            state::go(Route::AdminDocument)
                        })
                    }))
                    .child(button("片源脚本", Btn::Secondary, || {
                        state::go(Route::AdminScripts)
                    }))
                    .child(button("片源、直播与分类", Btn::Secondary, || {
                        state::go(Route::AdminCatalog)
                    }))
                    .child(button("站点与服务配置", Btn::Secondary, || {
                        state::go(Route::AdminSettings)
                    }))
                    .child(button("用户组权限", Btn::Secondary, || {
                        state::go(Route::AdminAccess(None))
                    }))
                    .child(field(
                        "查找账号",
                        m.query,
                        "用户名",
                        false,
                        |_| {},
                        move || m.load(1),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(7.0))
                            .child(button_enabled(
                                "查询",
                                Btn::Secondary,
                                move || m.busy.get(),
                                move || m.load(1),
                            ))
                            .child(button_enabled(
                                "新增账号",
                                Btn::Primary,
                                move || m.busy.get(),
                                move || m.select("add", ""),
                            )),
                    )
                    .child(dynamic(move || {
                        let action = m.action.get();
                        if action.is_empty() {
                            return view().into_element();
                        }
                        view()
                            .gap(px(6.0))
                            .p(px(10.0))
                            .bg(raised())
                            .child(
                                text(format!(
                                    "{} · {}",
                                    action_label(&action),
                                    if action == "add" {
                                        "新账号".into()
                                    } else {
                                        m.target.get_untracked()
                                    }
                                ))
                                .text_color(text_color()),
                            )
                            .children((action == "add").then(|| {
                                field("用户名", m.target, "新用户名", false, |_| {}, || {})
                            }))
                            .children(matches!(action.as_str(), "add" | "changePassword").then(
                                || field("新密码", m.password, "输入新密码", true, |_| {}, || {}),
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(button_enabled(
                                        "确认操作",
                                        if matches!(
                                            action.as_str(),
                                            "ban" | "deleteUser" | "cancelAdmin"
                                        ) {
                                            Btn::Danger
                                        } else {
                                            Btn::Primary
                                        },
                                        move || m.busy.get(),
                                        move || m.confirm(),
                                    ))
                                    .child(button_enabled(
                                        "取消",
                                        Btn::Ghost,
                                        move || m.busy.get(),
                                        move || m.select("", ""),
                                    )),
                            )
                            .into_element()
                    }))
                    .child(dynamic(move || {
                        let rows = m.users.get();
                        let page = rows.page.max(1);
                        let last = rows.total_pages.max(1);
                        view()
                            .gap(px(6.0))
                            .child(
                                text(format!("共 {} 个账号 · 第 {page}/{last} 页", rows.total))
                                    .text_color(muted()),
                            )
                            .children(rows.users.into_iter().map(|user| {
                                let editable = user.username != self_name.get()
                                    && user.role != "owner"
                                    && (root || user.role == "user");
                                let mut actions = vec![];
                                if editable {
                                    actions.extend([
                                        if user.banned { "unban" } else { "ban" },
                                        "changePassword",
                                        "deleteUser",
                                    ]);
                                    if root {
                                        actions.push(if user.role == "admin" {
                                            "cancelAdmin"
                                        } else {
                                            "setAdmin"
                                        });
                                    }
                                }
                                view()
                                    .flex_row()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .p(px(7.0))
                                    .bg(surface())
                                    .child(
                                        text(format!(
                                            "{} · {}{}",
                                            user.username,
                                            user.role,
                                            if user.banned { " · 已封禁" } else { "" }
                                        ))
                                        .flex_1()
                                        .min_w(px(120.0))
                                        .number_of_lines(1)
                                        .text_color(text_color()),
                                    )
                                    .children(
                                        (root || editable || user.username == self_name.get())
                                            .then(|| {
                                                let name = user.username.clone();
                                                button("登录设备", Btn::Secondary, move || {
                                                    state::go(Route::AdminDevices(name.clone()))
                                                })
                                            }),
                                    )
                                    .children((editable || user.username == self_name.get()).then(
                                        || {
                                            let name = user.username.clone();
                                            button("账号权限", Btn::Secondary, move || {
                                                state::go(Route::AdminAccess(Some(name.clone())))
                                            })
                                        },
                                    ))
                                    .children(actions.into_iter().map(|action| {
                                        let name = user.username.clone();
                                        button_enabled(
                                            action_label(action),
                                            Btn::Ghost,
                                            move || m.busy.get(),
                                            move || m.select(action, &name),
                                        )
                                    }))
                                    .into_element()
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(5.0))
                                    .child(button_enabled(
                                        "上一页",
                                        Btn::Ghost,
                                        move || page <= 1 || m.busy.get(),
                                        move || m.load(page - 1),
                                    ))
                                    .child(button_enabled(
                                        "下一页",
                                        Btn::Ghost,
                                        move || page >= last || m.busy.get(),
                                        move || m.load(page + 1),
                                    )),
                            )
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}
