use super::*;
use crate::catalog_channels::{GROUPS, URLS};

fn save(key: &str, value: &str) {
    let mut channels = state::settings().get_untracked().channels;
    match channels.set(key, value.trim()) {
        Ok(true) => state::update_settings(|s| s.channels = channels),
        Err(e) => state::toast(e.message(), ToastTone::Error),
        Ok(false) => (),
    }
}

pub fn panel() -> AnyElement {
    let open = signal(false);
    view()
        .gap(px(8.0))
        .child(button(
            "片库数据与图片渠道",
            Btn::Secondary,
            move || open.set(!open.get()),
        ))
        .child(when(
            move || open.get(),
            || {
                view()
                    .gap(px(12.0))
                    .children(GROUPS.iter().map(|&(label, primary, backup, choices)| {
                        view()
                            .gap(px(6.0))
                            .child(field_label(label))
                            .children([("首选", primary), ("备用", backup)].into_iter().map(
                                |(kind, key)| {
                                    dynamic(move || {
                                        let channels = state::settings().get().channels;
                                        view()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(text(kind).text_color(muted()))
                                            .children(choices.iter().map(|&(id, label)| {
                                                button(
                                                    label,
                                                    if channels.get(key) == id {
                                                        Btn::Primary
                                                    } else {
                                                        Btn::Secondary
                                                    },
                                                    move || save(key, id),
                                                )
                                            }))
                                            .into_element()
                                    })
                                },
                            ))
                            .into_element()
                    }))
                    .children(URLS.iter().map(|&(label, key)| {
                        let draft = signal(
                            state::settings()
                                .get_untracked()
                                .channels
                                .get(key)
                                .to_string(),
                        );
                        let commit = move || save(key, &draft.get_untracked());
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(view().flex_1().child(field(
                                label,
                                draft,
                                "https://",
                                false,
                                |_| {},
                                commit,
                            )))
                            .child(button("保存", Btn::Secondary, commit))
                            .into_element()
                    }))
                    .into_element()
            },
        ))
        .into_element()
}
