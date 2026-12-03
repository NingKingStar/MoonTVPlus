use super::*;
use crate::offline::{self, Episode};
pub fn select_episodes(player: Signal<state::PlayerState>) -> AnyElement {
    use std::collections::BTreeSet;
    let expanded = signal(false);
    let identity = computed(move || player.get().trace.map(|t| (t.source, t.id)));
    when(
        move || identity.get().is_some(),
        move || {
            view()
        .gap(px(5.0))
        .child(button("本机下载 · 选择剧集", Btn::Secondary,
            move || expanded.set(!expanded.get())))
        .child(when(move || expanded.get(), move || dynamic(move || {
            let _identity = identity.get();
            let p = player.get_untracked();
            let Some(trace) = p.trace else {return view().into_element()};
            let queue = stored(p.queue);
            let trace = stored(trace);
            let profile = stored(state::session().get_untracked().profile);
            let selected = signal(BTreeSet::<usize>::new());
            let busy = signal(false);
            let result = signal(String::new());
            let lifecycle = Owner::current();
            view().gap(px(5.0))
                .child(dynamic(move || {
                    let selection = selected.get();
                    view().flex_row().flex_wrap().gap(px(4.0))
                        .children(queue.get().iter().enumerate().map(|(i,q)| {
                            button_enabled(q.title.clone(), if selection.contains(&i) {Btn::Primary} else {Btn::Secondary},
                                move || busy.get(), move || selected.update(|s| {if !s.remove(&i) {s.insert(i);}}))
                        })).into_element()
                }))
                .child(view().flex_row().flex_wrap().gap(px(6.0))
                    .child(button_enabled("全选", Btn::Secondary, move || busy.get(),
                        move || selected.set((0..queue.get().len()).collect())))
                    .child(button_enabled("清除选择", Btn::Ghost, move || busy.get() || selected.get().is_empty(),
                        move || selected.set(Default::default())))
                    .child(button_enabled("下载选中剧集", Btn::Primary, move || busy.get() || selected.get().is_empty(), move || {
                        if busy.get_untracked() {return}
                        let q = queue.get();
                        let t = trace.get();
                        let who = profile.get();
                        let indices = selected.get_untracked();
                        let prefs = state::settings().get_untracked().download_options;
                        busy.set(true);
                        result.set("正在加入下载队列…".into());
                        lifecycle.run(|| spawn(async move {
                            let (tx,rx) = tokio::sync::oneshot::channel();
                            let started = std::thread::Builder::new().name("moontv-enqueue".into()).spawn(move || {
                                let mut added = 0;
                                let mut skipped = 0;
                                let mut failed = BTreeSet::new();
                                let mut message = String::new();
                                for i in indices {
                                    let Some(item) = q.get(i) else {continue};
                                    let e = Episode { source:t.source.clone(),id:t.id.clone(),index:item.index,
                                        title:t.title.clone(),episode:item.title.clone(),source_name:t.source_name.clone(),
                                        year:t.year.clone(),total:t.total_episodes };
                                    if offline::complete(&who,&e).is_some() {skipped+=1;continue}
                                    match offline::start_with(&who,e,Some(item.network_fallback.as_ref().unwrap_or(&item.url)),prefs) {
                                        Ok(())=> added+=1,
                                        Err(err)=> {failed.insert(i);if message.is_empty(){message=err}}
                                    }
                                }
                                let _=tx.send((added,skipped,failed,message));
                            });
                            if started.is_ok() && let Ok((added,skipped,failed,message))=rx.await {
                                result.set(format!("已加入 {added} 集，已下载 {skipped} 集，待重试 {} 集  {message}",failed.len()));
                                selected.set(failed);
                            } else {result.set("未能加入队列，请重试".into())}
                            busy.set(false);
                        }));
                    })))
                .child(dynamic(move || text(result.get()).text_color(muted()).into_element()))
                .into_element()
        })))
        .into_element()
        },
    ).into_element()
}
pub fn page() -> AnyElement {
    let lifecycle = Owner::current();
    let profile = stored(state::session().get_untracked().profile);
    let rows = signal(offline::tasks(&profile.get()));
    let prefs = computed(|| state::settings().get().download_options);
    let set_pref = move |v: offline::Options| match offline::set_options(&profile.get(), v) {
        Ok(()) => state::update_settings(|s| s.download_options = v),
        Err(err) => state::toast(err, ToastTone::Error),
    };
    let export_dir = signal(offline::export::chosen_directory(&profile.get()));
    let select_folder = move || {
        let dialog = nsh_core::element::pick_paths(
            nsh_core::file_dialog::OpenDialog::folders().title("选择下载完成后的导出目录"),
        );
        lifecycle.run(|| {
            spawn(async move {
                match dialog.await {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            match offline::export::choose_directory(&profile.get(), path) {
                                Ok(()) => {
                                    export_dir.set(Some(path.clone()));
                                    set_pref(offline::Options {
                                        mode: offline::Destination::Filesystem,
                                        ..prefs.get_untracked()
                                    });
                                }
                                Err(err) => state::toast(err, ToastTone::Error),
                            }
                        }
                    }
                    Ok(None) => (),
                    Err(_) => state::toast("无法打开目录选择窗口", ToastTone::Error),
                }
            })
        });
    };
    let confirm = signal(None::<Episode>);
    let refresh = move || {
        let next = offline::tasks(&profile.get());
        if rows.get_untracked() != next {
            rows.set(next);
        }
    };
    set_interval(std::time::Duration::from_secs(1), refresh);
    page_scroll(
        view()
            .gap(px(10.0))
            .child(page_head(
                "本机下载",
                "按实例与账号保存在这台电脑，下载完成后可离线播放",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(dynamic(move || {
                let v = prefs.get();
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .items_center()
                    .children(
                        [
                            (offline::Destination::Indexeddb, "离线库"),
                            (offline::Destination::Browser, "手动导出"),
                            (offline::Destination::Filesystem, "完成后自动导出"),
                        ]
                        .into_iter()
                        .map(|(mode, label)| {
                            button(
                                label,
                                if v.mode == mode {
                                    Btn::Primary
                                } else {
                                    Btn::Secondary
                                },
                                move || {
                                    if mode == offline::Destination::Filesystem
                                        && export_dir.get_untracked().is_none()
                                    {
                                        select_folder()
                                    } else {
                                        set_pref(offline::Options { mode, ..v })
                                    }
                                },
                            )
                        }),
                    )
                    .children(
                        (v.mode == offline::Destination::Filesystem)
                            .then(|| button("选择导出目录", Btn::Secondary, select_folder)),
                    )
                    .children((v.mode == offline::Destination::Filesystem).then(|| {
                        text(
                            export_dir.get().map_or_else(
                                || "需在本机选择目录".into(),
                                |p| p.display().to_string(),
                            ),
                        )
                        .text_color(muted())
                    }))
                    .child(text("并行任务").text_color(muted()))
                    .children([1, 2, 4, 6, 10].into_iter().map(|parallel| {
                        button(
                            format!("{parallel}"),
                            if parallel == v.parallel {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || set_pref(offline::Options { parallel, ..v }),
                        )
                    }))
                    .child(text("每项分片数").text_color(muted()))
                    .children([1, 2, 4, 8, 16, 32].into_iter().map(|segments| {
                        button(
                            format!("{segments}"),
                            if segments == v.segments {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || set_pref(offline::Options { segments, ..v }),
                        )
                    }))
                    .child(text("网络超时").text_color(muted()))
                    .children([15, 30, 35, 60, 120, 300].into_iter().map(|timeout| {
                        button(
                            format!("{timeout} 秒"),
                            if timeout == v.timeout {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || set_pref(offline::Options { timeout, ..v }),
                        )
                    }))
                    .child(button(
                        "打开本资料下载目录",
                        Btn::Secondary,
                        move || match offline::directory(&profile.get()) {
                            Ok(p) => {
                                let _answer = nsh_core::element::open_path(p);
                            }
                            Err(err) => state::toast(err, ToastTone::Error),
                        },
                    ))
                    .into_element()
            }))
            .child(dynamic(move || {
                let tasks = rows.get();
                if tasks.is_empty() {
                    return empty_state(
                        Icon::Film,
                        "暂无本机下载",
                        "播放页右侧栏可以选择要保存的剧集。",
                        None,
                    );
                }
                view()
                    .gap(px(7.0))
                    .children(tasks.into_iter().map(|t| {
                        let e = stored(t.episode);
                        let running = matches!(t.phase.as_str(), "下载中" | "等待");
                        let done = t.phase == "已完成";
                        let confirmed = confirm.get().as_ref() == Some(&e.get());
                        view()
                            .gap(px(5.0))
                            .p(px(12.0))
                            .rounded(px(RADIUS_CARD))
                            .bg(surface())
                            .child(
                                text(format!("{} · {}", e.get().title, e.get().episode))
                                    .number_of_lines(2)
                                    .text_color(text_color()),
                            )
                            .child(
                                text(format!(
                                    "{} · {} 个文件 · {:.1} MiB  {}",
                                    t.phase,
                                    t.objects,
                                    t.bytes as f64 / 1048576.0,
                                    t.message
                                ))
                                .text_color(muted()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(done.then(|| {
                                        button("离线播放", Btn::Primary, move || {
                                            state::play_local(&e.get())
                                        })
                                    }))
                                    .children(done.then(|| {
                                        button("合并导出", Btn::Secondary, move || {
                                            let e = e.get();
                                            let profile = profile.get();
                                            let ext = match offline::export::extension(&profile, &e)
                                            {
                                                Ok(v) => v,
                                                Err(err) => {
                                                    state::toast(err, ToastTone::Error);
                                                    return;
                                                }
                                            };
                                            let dialog = nsh_core::element::pick_save_path(
                                                nsh_core::file_dialog::SaveDialog::new()
                                                    .title("导出本集")
                                                    .file_name(format!(
                                                        "MoonTVPlus-{}.{}",
                                                        e.index + 1,
                                                        ext
                                                    ))
                                                    .filter(
                                                        nsh_core::file_dialog::FileFilter::new(
                                                            "媒体文件",
                                                            [ext],
                                                        ),
                                                    ),
                                            );
                                            lifecycle.run(|| {
                                                spawn(async move {
                                                    let dest = match dialog.await {
                                                        Ok(Some(p)) => p,
                                                        Ok(None) => return,
                                                        Err(_) => {
                                                            state::toast(
                                                                "无法打开保存窗口",
                                                                ToastTone::Error,
                                                            );
                                                            return;
                                                        }
                                                    };
                                                    let (tx, rx) = tokio::sync::oneshot::channel();
                                                    std::thread::spawn(move || {
                                                        let _ = tx.send(offline::export::save(
                                                            &profile, &e, &dest,
                                                        ));
                                                    });
                                                    match rx.await {
                                                        Ok(Ok(())) => state::toast(
                                                            "已导出本集",
                                                            ToastTone::Success,
                                                        ),
                                                        Ok(Err(err)) => {
                                                            state::toast(err, ToastTone::Error)
                                                        }
                                                        Err(_) => state::toast(
                                                            "导出任务已中止",
                                                            ToastTone::Error,
                                                        ),
                                                    }
                                                })
                                            });
                                        })
                                    }))
                                    .child(button(
                                        if running {
                                            "暂停"
                                        } else if done {
                                            "校验并补全"
                                        } else {
                                            "恢复 / 重试"
                                        },
                                        Btn::Secondary,
                                        move || {
                                            if running {
                                                offline::pause(&profile.get(), &e.get())
                                            } else if let Err(err) = offline::start_with(
                                                &profile.get(),
                                                e.get(),
                                                None,
                                                prefs.get_untracked(),
                                            ) {
                                                state::toast(err, ToastTone::Error);
                                            }
                                            refresh();
                                        },
                                    ))
                                    .children((!running).then(|| {
                                        button(
                                            if confirmed {
                                                "确认移除本集文件"
                                            } else {
                                                "移除"
                                            },
                                            Btn::Danger,
                                            move || {
                                                if confirmed {
                                                    if let Err(err) =
                                                        offline::remove(&profile.get(), &e.get())
                                                    {
                                                        state::toast(err, ToastTone::Error);
                                                    }
                                                    confirm.set(None);
                                                    refresh();
                                                } else {
                                                    confirm.set(Some(e.get()));
                                                }
                                            },
                                        )
                                    }))
                                    .children(confirmed.then(|| {
                                        button("取消", Btn::Ghost, move || confirm.set(None))
                                    })),
                            )
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}
