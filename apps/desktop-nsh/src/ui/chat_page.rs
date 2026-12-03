use super::*;
use crate::ai_chat::{self, Event, Message};
use nsh_core::storage::Storage;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

pub fn page(topic: Option<(String, String, usize)>) -> AnyElement {
    page_scroll(content(
        topic,
        Some(button("返回", Btn::Ghost, state::back)),
    ))
}
pub fn content(topic: Option<(String, String, usize)>, back: Option<AnyElement>) -> AnyElement {
    let session = state::session().get_untracked();
    let title = topic
        .as_ref()
        .map(|(title, _, _)| format!("问片 · {title}"))
        .unwrap_or_else(|| "AI 问片".into());
    let context = stored(
        topic
            .as_ref()
            .map(|(name, year, index)| json!({"title":name,"year":year,"currentEpisode":index+1})),
    );
    use sha2::{Digest, Sha256};
    let identity = json!([
        session.base,
        session.username,
        topic.as_ref().map(|(title, year, _)| (title, year))
    ])
    .to_string();
    let key = stored(format!(
        "moontv.nsh.ai.v1.{:x}",
        Sha256::digest(identity.as_bytes())
    ));
    let history = signal(
        Storage::get_item(&key.get())
            .and_then(|s| serde_json::from_str::<Vec<Message>>(&s).ok())
            .unwrap_or_default(),
    );
    let draft = signal(String::new());
    let question = signal(String::new());
    let answer = signal(Message::default());
    let message = signal(String::new());
    let busy = signal(false);
    let confirm_clear = signal(false);
    let owner = Owner::current();
    let worker = stored(Rc::new(RefCell::new(
        None::<nsh_core::element::Spawned<()>>,
    )));
    let send = move || {
        let text = draft.get_untracked().trim().to_owned();
        if busy.get_untracked() || text.is_empty() {
            return;
        }
        let session = state::session().get_untracked();
        let stream = ai_chat::open(
            &session.base,
            &session.token,
            &text,
            context.get(),
            &history.get_untracked(),
        );
        let mut events = match stream {
            Ok(s) => s,
            Err(e) => {
                message.set(e.message());
                return;
            }
        };
        question.set(text.clone());
        answer.set(Message {
            role: "assistant".into(),
            ..Default::default()
        });
        message.set(String::new());
        busy.set(true);
        draft.set(String::new());
        let task = owner.run(|| {
            spawn(async move {
                while let Some(ev) = events.recv().await {
                    if state::session().get_untracked().generation != session.generation {
                        return;
                    }
                    match ev {
                        Event::Done => {
                            let mut rows = history.get_untracked();
                            rows.push(Message {
                                role: "user".into(),
                                content: text.clone(),
                                ..Default::default()
                            });
                            rows.push(answer.get_untracked());
                            if rows.len() > 80 {
                                rows.drain(0..rows.len() - 80);
                            }
                            if let Ok(value) = serde_json::to_string(&rows)
                                && Storage::set_item(key.get(), value).is_err()
                            {
                                message.set("本次回答已显示，本机历史写入失败".into());
                            }
                            history.set(rows);
                            question.set(String::new());
                            answer.set(Message::default());
                            break;
                        }
                        Event::Failure(reason) => {
                            message.set(reason);
                            draft.set(text.clone());
                            break;
                        }
                        event => answer.update(|m| ai_chat::apply(m, event)),
                    }
                }
                busy.set(false);
            })
        });
        worker.get().replace(Some(task));
    };
    let stop = move || {
        if let Some(task) = worker.get().take() {
            task.cancel();
        }
        draft.set(question.get_untracked());
        busy.set(false);
        message.set("已停止生成".into());
    };
    view()
        .gap(px(12.0))
        .child(page_head(
            title,
            "使用当前实例配置的问片服务",
            back.into_iter().collect(),
        ))
        .child(dynamic(move || {
            view()
                .gap(px(7.0))
                .children(history.get().iter().map(bubble))
                .into_element()
        }))
        .child(when(
            move || !question.get().is_empty(),
            move || {
                view()
                    .gap(px(7.0))
                    .child(text(move || question.get()).text_color(text_color()))
                    .child(dynamic(move || bubble(&answer.get())))
            },
        ))
        .child(text(move || message.get()).text_color(muted()))
        .child(
            input()
                .value(move || draft.get())
                .on_change(move |s: &str| draft.set(s.into()))
                .on_submit(move |_: &str| send())
                .placeholder("输入关于影片的问题")
                .h(px(40.0))
                .px(px(10.0))
                .bg(raised())
                .text_color(text_color())
                .focus_visible(keyboard_focus),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(button_enabled(
                    "发送",
                    Btn::Primary,
                    move || busy.get() || draft.get().trim().is_empty(),
                    send,
                ))
                .child(when(
                    move || busy.get(),
                    move || button("停止", Btn::Secondary, stop),
                ))
                .child(dynamic(move || {
                    if history.get().is_empty() || busy.get() {
                        return view().into_element();
                    }
                    if confirm_clear.get() {
                        view()
                            .flex_row()
                            .gap(px(4.0))
                            .child(button("确认清除此对话", Btn::Danger, move || {
                                Storage::remove_item(&key.get());
                                if Storage::get_item(&key.get()).is_none() {
                                    history.set(vec![]);
                                    question.set(String::new());
                                    answer.set(Message::default());
                                }
                                confirm_clear.set(false);
                            }))
                            .child(button("取消", Btn::Ghost, move || {
                                confirm_clear.set(false)
                            }))
                            .into_element()
                    } else {
                        button("清除历史", Btn::Ghost, move || confirm_clear.set(true))
                    }
                })),
        )
        .into_element()
}
fn bubble(m: &Message) -> AnyElement {
    view()
        .p(px(10.0))
        .gap(px(4.0))
        .rounded(px(RADIUS_CARD))
        .bg(if m.role == "user" {
            raised()
        } else {
            surface()
        })
        .child(
            text(if m.role == "user" {
                "我"
            } else {
                "问片助手"
            })
            .text_size(px(12.0))
            .text_color(muted()),
        )
        .children((!m.content.is_empty()).then(|| text(m.content.clone()).text_color(text_color())))
        .children(m.tool_calls.iter().map(|t| {
            let status = match t.ok {
                Some(true) => "完成",
                Some(false) => "失败",
                None => "执行中",
            };
            view()
                .gap(px(2.0))
                .child(text(format!("{} · {status}", t.name)).text_color(accent()))
                .children((!t.result.is_empty()).then(|| {
                    text(t.result.clone())
                        .text_size(px(12.0))
                        .text_color(muted())
                }))
                .into_element()
        }))
        .children(m.compressed_summaries.iter().map(|s| {
            text(format!("已压缩上下文 · {s}"))
                .text_color(muted())
                .into_element()
        }))
        .into_element()
}
