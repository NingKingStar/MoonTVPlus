use crate::{model::resolve_url, state};
use nsh_core::prelude::*;
use serde_json::Value;
#[derive(Clone, Default, PartialEq)]
pub(super) struct Style {
    base: String,
    login: String,
    register: String,
    home: String,
    pub(super) loading: String,
    pub(super) rating: String,
    pub(super) thumb: String,
    pub(super) preset: String,
    pub(super) custom: String,
}
fn asset(base: &str, raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let resolved = resolve_url(base, raw);
    let Ok(url) = url::Url::parse(&resolved) else {
        return String::new();
    };
    if matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
    {
        url.into()
    } else {
        String::new()
    }
}
pub(super) fn remember(base: &str, v: &Value) {
    let get = |k: &str| v[k].as_str().unwrap_or("");
    global::<Style>().set(Style {
        base: base.into(),
        login: asset(base, get("loginBackgroundImage")),
        register: asset(base, get("registerBackgroundImage")),
        home: asset(base, get("homeBackgroundImage")),
        loading: get("loadingStyle").into(),
        rating: get("rateBadgeStyle").into(),
        thumb: get("progressThumbType").into(),
        preset: get("progressThumbPresetId").into(),
        custom: asset(base, get("progressThumbCustomUrl")),
    });
}
#[derive(Default, Clone, PartialEq)]
struct Backdrop(Vec<String>);
fn matched_backdrop(v: &Value, title: &str, year: &str) -> Option<String> {
    if v["title"].as_str()?.trim() != title.trim()
        || (!year.trim().is_empty() && v["releaseDate"].as_str()?.get(..4) != Some(year.trim()))
    {
        return None;
    }
    let url = url::Url::parse(v["backdrop"].as_str()?).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("image.tmdb.org")
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}
pub(super) fn player_backdrop() -> AnyElement {
    dynamic(|| {
        let sources = stored(global::<Backdrop>().get().0);
        let i = signal(0usize);
        dynamic(move || {
            let Some(url) = sources.get().get(i.get()).cloned() else {
                return view().into_element();
            };
            image(url)
                .w_full()
                .h(px(104.))
                .rounded(px(9.))
                .object_fit(ResizeMode::Cover)
                .on_error(move |_: &str| i.update(|idx| *idx += 1))
                .into_element()
        })
    })
    .into_element()
}
pub(super) fn install() {
    let work = computed(|| {
        let s = state::session().get();
        if !s.connected()
            || state::route() != state::Route::Player
            || state::settings().get().tmdb_backdrop_disabled
        {
            return None;
        }
        let p = state::player().get();
        let w = p.work?;
        // A plain URL or live channel has no reliable TMDB identity.
        if w.candidates.is_empty()
            || w.candidates
                .iter()
                .any(|c| crate::live::station_key(&c.source, &c.id).is_some())
        {
            return None;
        }
        Some((
            s.generation,
            s.base,
            w.title,
            w.year,
            state::settings().get().channels,
        ))
    });
    effect(move || {
        let selected = work.get();
        global::<Backdrop>().set(Default::default());
        let Some(key) = selected else {
            return;
        };
        let token = state::session().get_untracked().token;
        spawn(async move {
            let path = format!(
                "api/tmdb-details?title={}",
                crate::model::encode_query(&key.2)
            );
            if let Ok(v) = crate::account::account_json(&key.1, &token, &path, "GET", None).await
                && let Some(url) = matched_backdrop(&v, &key.2, &key.3)
                && work.get_untracked().as_ref() == Some(&key)
            {
                global::<Backdrop>().set(Backdrop(crate::catalog_channels::artwork(
                    &key.1, &url, &key.4,
                )));
            }
        });
    });

    let target = computed(|| {
        let owner = state::session().get();
        if owner.connected() {
            return Some((owner.generation, owner.base));
        }
        match state::route() {
            state::Route::Register(base) => Some((owner.generation, base)),
            _ => None,
        }
    });
    effect(move || {
        let Some(key) = target.get() else {
            global::<Style>().set(Default::default());
            return;
        };
        spawn(async move {
            if let Ok(v) = crate::api::server_config(&key.1).await
                && target.get_untracked() == Some(key.clone())
            {
                remember(&key.1, &v);
            }
        });
    });
}
pub(super) fn current() -> Style {
    let s = global::<Style>().get();
    if state::session().get().base.trim_end_matches('/') == s.base.trim_end_matches('/') {
        s
    } else {
        Style::default()
    }
}
pub(super) fn banner(location: &'static str) -> AnyElement {
    dynamic(move||{
        let s=global::<Style>().get();
        let url=match location{
            "login" if s.base.trim_end_matches('/')==state::connect_draft().get().instance.trim_end_matches('/')=>s.login,
            "register" if matches!(state::route(),state::Route::Register(ref b) if b.trim_end_matches('/')==s.base.trim_end_matches('/'))=>s.register,
            "home" if state::session().get().connected() && s.base.trim_end_matches('/')==state::session().get().base.trim_end_matches('/')=>s.home,
            _=>String::new()
        };
        if url.is_empty(){return view().into_element();}
        let failed=signal(false);
        when(move||!failed.get(),move||image(url.clone()).w_full().h(px(140.)).rounded(px(12.)).object_fit(ResizeMode::Cover)
            .on_error(move|_:&str|failed.set(true))).into_element()
    }).into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backdrop_checks_origin_and_work_before_placing_art() {
        let mut reply = serde_json::json!({"title":"回声档案","releaseDate":"2026-01-12","backdrop":"https://image.tmdb.org/t/p/w1280/fixture.jpg"});
        assert!(matched_backdrop(&reply, "回声档案", "2026").is_some());
        assert!(matched_backdrop(&reply, "回声档案", "2025").is_none());
        assert!(matched_backdrop(&reply, "另一部", "2026").is_none());
        reply["backdrop"] = "https://example.invalid/fixture.jpg".into();
        assert!(matched_backdrop(&reply, "回声档案", "").is_none());
    }
}
