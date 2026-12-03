use super::*;
use crate::server_download::{self, Task};

#[derive(Clone, Copy)]
enum Operation {
    Refresh,
    Retry,
    Remove,
}
pub fn page() -> AnyElement {
    let rows = signal(Vec::<Task>::new());
    let busy = signal(false);
    let message = signal(String::new());
    let confirm = signal(String::new());
    let lifecycle = Owner::current();
    let load = move |op: Operation, id: String| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        if !owner.connected() || !owner.server_downloads {
            return;
        }
        busy.set(true);
        confirm.set(String::new());
        lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    if !matches!(op, Operation::Refresh) {
                        server_download::change(
                            &owner.base,
                            &owner.token,
                            &id,
                            matches!(op, Operation::Remove),
                        )
                        .await?;
                    }
                    server_download::tasks(&owner.base, &owner.token).await
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(tasks) => {
                        message.set(if tasks.is_empty() {
                            "暂无实例下载任务".into()
                        } else {
                            format!("{} 项任务", tasks.len())
                        });
                        state::remember_downloads(&tasks);
                        rows.set(tasks);
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    };
    load(Operation::Refresh, String::new());
    set_interval(std::time::Duration::from_secs(5), move || {
        if confirm.get_untracked().is_empty()
            && rows
                .get_untracked()
                .iter()
                .any(|r| matches!(r.status.as_str(), "pending" | "downloading"))
        {
            load(Operation::Refresh, String::new());
        }
    });
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "实例下载",
                "任务和媒体保存在当前实例",
                vec![
                    button("返回", Btn::Ghost, state::back),
                    button_enabled(
                        "刷新",
                        Btn::Secondary,
                        move || busy.get(),
                        move || load(Operation::Refresh, String::new()),
                    ),
                ],
            ))
            .child(
                text(move || {
                    if busy.get() {
                        "正在同步…".into()
                    } else {
                        message.get()
                    }
                })
                .text_color(muted()),
            )
            .child(dynamic(move || {
                view()
                    .gap(px(8.0))
                    .children(rows.get().into_iter().map(|row| {
                        let id = row.id.clone();
                        let other = id.clone();
                        let complete = row.status == "completed";
                        let retry = matches!(row.status.as_str(), "error" | "paused");
                        let confirmed = confirm.get() == id;
                        let label = match row.status.as_str() {
                            "pending" => "等待",
                            "downloading" => "下载中",
                            "completed" => "已完成",
                            "paused" => "已暂停",
                            "error" => "失败",
                            _ => "未知状态",
                        };
                        view()
                            .rounded(px(RADIUS_CARD))
                            .bg(surface())
                            .p(px(12.0))
                            .gap(px(6.0))
                            .child(
                                text(row.title.clone())
                                    .text_color(text_color())
                                    .number_of_lines(1),
                            )
                            .child(
                                text(format!(
                                    "{} · 第 {} 集 · {} · {:.0}%",
                                    row.source,
                                    row.episode_index + 1,
                                    label,
                                    row.progress
                                ))
                                .text_color(muted()),
                            )
                            .child(progress_bar(
                                (row.progress as f32 / 100.0).clamp(0.0, 1.0),
                                3.0,
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .children(complete.then(|| {
                                        button("播放", Btn::Primary, move || {
                                            state::play_download(&row)
                                        })
                                    }))
                                    .children(retry.then(|| {
                                        button_enabled(
                                            "重试",
                                            Btn::Secondary,
                                            move || busy.get(),
                                            move || load(Operation::Retry, other.clone()),
                                        )
                                    }))
                                    .child(button_enabled(
                                        if confirmed {
                                            "确认删除任务及媒体"
                                        } else {
                                            "删除"
                                        },
                                        Btn::Danger,
                                        move || busy.get(),
                                        move || {
                                            if confirmed {
                                                load(Operation::Remove, id.clone());
                                            } else {
                                                confirm.set(id.clone());
                                            }
                                        },
                                    ))
                                    .children(confirmed.then(|| {
                                        button("取消", Btn::Ghost, move || {
                                            confirm.set(String::new())
                                        })
                                    })),
                            )
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}
