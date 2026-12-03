use super::*;
use crate::{
    acg::{self, Resource, SOURCES, public_link},
    api_transport::ApiError,
};

#[derive(Clone, Default, PartialEq)]
struct Results {
    rows: Vec<Resource>,
    message: String,
    page: u32,
    more: bool,
}

#[derive(Clone, Copy)]
struct Search {
    owner: Owner,
    query: Stored<String>,
    source: Signal<usize>,
    generation: Signal<u64>,
    result: Signal<Results>,
    missing: Signal<[bool; 4]>,
}
impl Search {
    fn fetch(self, source: usize, page: u32) {
        let session = state::session().get_untracked();
        if !session.connected() || self.missing.get_untracked()[source] {
            return;
        }
        let key = self.generation.get_untracked().wrapping_add(1);
        self.generation.set(key);
        self.source.set(source);
        self.result.set(Results {
            page,
            message: "正在查找资源…".into(),
            ..Default::default()
        });
        let query = self.query.get();
        self.owner.run(|| {
            spawn(async move {
                let value = acg::search(&session.base, &session.token, source, &query, page).await;
                if self.generation.get_untracked() != key
                    || state::session().get_untracked().generation != session.generation
                {
                    return;
                }
                let mut result = Results {
                    page,
                    ..Default::default()
                };
                result.message = match value {
                    Ok(response) => {
                        result.more = response.more;
                        result.rows = response.rows;
                        if result.rows.is_empty() {
                            "本页没有可显示的资源".into()
                        } else {
                            format!("第 {page} 页 · {} 条资源", result.rows.len())
                        }
                    }
                    Err(ApiError::Http(404 | 405)) => {
                        self.missing.update(|m| m[source] = true);
                        "当前实例未提供这个资源接口".into()
                    }
                    Err(ApiError::Http(503)) => "此来源尚未配置或暂不可用，可选择其他来源".into(),
                    Err(ApiError::Http(502)) => "来源未返回有效 RSS，可稍后重试".into(),
                    Err(e) => e.message(),
                };
                self.result.set(result);
            })
        });
    }
}

pub fn section() -> AnyElement {
    let submitted = computed(|| state::search_state().get().query);
    dynamic(move || {
        let query = submitted.get();
        if query.trim().is_empty() || !state::session().get().connected() {
            return view().into_element();
        }
        let open = signal(false);
        view()
            .child(button("动漫资源", Btn::Secondary, move || {
                open.set(!open.get())
            }))
            .child(when(move || open.get(), move || controls(query.clone())))
            .into_element()
    })
    .into_element()
}

fn controls(query: String) -> AnyElement {
    let s = Search {
        owner: Owner::current(),
        query: stored(query),
        source: signal(usize::MAX),
        generation: signal(0),
        result: signal(Results::default()),
        missing: signal([false; 4]),
    };
    view()
        .gap(px(8.0))
        .child(dynamic(move || {
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(SOURCES.iter().enumerate().map(|(i, (_, label))| {
                    button_enabled(
                        *label,
                        if s.source.get() == i {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || s.missing.get()[i],
                        move || s.fetch(i, 1),
                    )
                }))
                .into_element()
        }))
        .child(dynamic(move || {
            let result = s.result.get();
            let source = s.source.get();
            view()
                .gap(px(6.0))
                .child(note(result.message))
                .children(result.rows.into_iter().map(|r| {
                    let download =
                        public_link(&r.torrent_url, true).or_else(|| public_link(&r.link, true));
                    let detail = public_link(&r.link, false);
                    view()
                        .gap(px(3.0))
                        .child(text(r.title).text_color(text_color()))
                        .child(note(r.pub_date))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(download.map(|link| {
                                    button("复制资源链接", Btn::Secondary, move || {
                                        nsh_core::element::set_clipboard(link.clone())
                                    })
                                }))
                                .children(detail.map(|link| {
                                    button("资源详情", Btn::Ghost, move || {
                                        let _answer = nsh_core::element::open_url(link.clone());
                                    })
                                })),
                        )
                        .into_element()
                }))
                .child(
                    view()
                        .flex_row()
                        .gap(px(6.0))
                        .children((source == 0 && result.page > 1).then(|| {
                            button("上一页", Btn::Secondary, move || {
                                s.fetch(0, result.page - 1)
                            })
                        }))
                        .children(result.more.then(|| {
                            button("下一页", Btn::Secondary, move || {
                                s.fetch(0, result.page + 1)
                            })
                        })),
                )
                .into_element()
        }))
        .into_element()
}
