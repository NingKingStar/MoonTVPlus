use super::*;
use crate::media_route::{self, Route as MediaRoute};
pub fn controls() -> AnyElement {
    let owner = state::session().get_untracked();
    if !owner.connected() {
        return view().into_element();
    }
    let lifecycle = Owner::current();
    let label = signal(String::new());
    let open = signal(false);
    let version = move || {
        let s = state::session().get_untracked();
        lifecycle.run(|| {
            spawn(async move {
                let r =
                    crate::account::account_json(&s.base, &s.token, "api/ad-filter", "GET", None)
                        .await;
                if state::session().get_untracked().generation == s.generation {
                    label.set(match r {
                        Ok(v) => v["version"].as_u64().map_or_else(
                            || "实例未提供规则版本".into(),
                            |n| format!("实例过滤规则版本 {n}"),
                        ),
                        Err(e) => e.message(),
                    });
                }
            })
        });
    };
    let custom = move || {
        let p = state::player().get_untracked();
        let generation = p.load_token;
        let Some(item) = p.current() else {
            return;
        };
        let Some(original) = item.original_url.clone() else {
            return;
        };
        let Some((protected, headers)) = crate::relay::download_source(&item.url) else {
            return;
        };
        let s = state::session().get_untracked();
        let source = p
            .trace
            .as_ref()
            .map(|t| t.source.clone())
            .unwrap_or_default();
        let Ok(raw) = media_route::address(&s.base, &original, &source, MediaRoute::Direct, false)
        else {
            return;
        };
        if !headers.is_empty() && !crate::model::same_origin(&raw, &protected) {
            label.set("专用请求头仅可用于原片源".into());
            return;
        }
        label.set("正在读取实例规则…".into());
        lifecycle.run(|| {
            spawn(async move {
                let result = crate::account::account_json(
                    &s.base,
                    &s.token,
                    "api/ad-filter?full=true",
                    "GET",
                    None,
                )
                .await;
                if state::session().get_untracked().generation != s.generation
                    || state::player().get_untracked().load_token != generation
                {
                    return;
                }
                match result {
                    Ok(v) => {
                        let version = v["version"].as_u64().unwrap_or(0);
                        let code = v["code"].as_str().unwrap_or_default();
                        if let Some(url) =
                            crate::relay::filter_url(&raw, &headers, &source, code.into(), version)
                        {
                            state::set_media_route(url);
                            label.set(if version == 0 || code.trim().is_empty() {
                                "已启用本机内置过滤".into()
                            } else {
                                format!("已载入版本 {version}，异常时保留可播清单")
                            });
                        } else {
                            label.set("此资源无法建立隔离过滤线路".into());
                        }
                    }
                    Err(e) => label.set(e.message()),
                }
            })
        });
    };
    let choose = move |mode: MediaRoute| {
        let p = state::player().get_untracked();
        let Some(item) = p.current() else {
            return;
        };
        let Some(original) = item.original_url.as_deref() else {
            return;
        };
        if crate::relay::download_source(&item.url).is_some_and(|(_, h)| !h.is_empty()) {
            label.set("此脚本源需要专用请求头，请保留当前媒体线路".into());
            return;
        }
        let s = state::session().get_untracked();
        let (name, proxy) = p
            .trace
            .as_ref()
            .map_or(("", false), |t| (t.source.as_str(), t.proxy_mode));
        match media_route::address(&s.base, original, name, mode, proxy) {
            Ok(raw) => {
                let url = crate::relay::url(&raw).unwrap_or(raw);
                if url == item.url {
                    label.set("已在使用此线路".into());
                    return;
                }
                state::set_media_route(url);
                if matches!(mode, MediaRoute::Filter) {
                    version();
                }
            }
            Err(err) => label.set(err),
        }
    };
    view()
        .gap(px(5.0))
        .child(button(
            "播放线路与广告过滤",
            Btn::Secondary,
            move || open.update(|v| *v = !*v),
        ))
        .child(dynamic(move || {
            if open.get() {
                view()
                    .gap(px(5.0))
                    .child(text("手动切换当前集。新线路失败时将恢复原线路。").text_color(muted()))
                    .child(
                        view().flex_row().flex_wrap().gap(px(5.0)).children(
                            [
                                ("源站直连", MediaRoute::Direct),
                                ("实例代理", MediaRoute::Proxy),
                                ("实例过滤", MediaRoute::Filter),
                                ("关闭过滤", MediaRoute::Unfiltered),
                            ]
                            .into_iter()
                            .map(|(name, mode)| button(name, Btn::Ghost, move || choose(mode))),
                        ),
                    )
                    .child(button("应用本机过滤规则", Btn::Secondary, custom))
                    .child(button("读取规则版本", Btn::Ghost, version))
                    .child(text(move || label.get()).text_color(muted()))
                    .into_element()
            } else {
                view().into_element()
            }
        }))
        .into_element()
}
