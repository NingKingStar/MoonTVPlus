use super::*;
use crate::media_tracks;
pub fn controls() -> AnyElement {
    let lifecycle = Owner::current();
    let rows = signal(Vec::<media_tracks::AudioTrack>::new());
    let status = signal(String::new());
    let busy = signal(false);
    let load = move |id: Option<u32>| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let p = state::player().get_untracked();
        let token = p.load_token;
        let url = p.url();
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result = media_tracks::tracks(&url, id, String::new()).await;
                if state::player().get_untracked().load_token != token
                    || state::session().get_untracked().generation != owner.generation
                {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(data) => {
                        if id.is_some()
                            && let Some(r) = data.iter().find(|r| r.selected)
                        {
                            media_tracks::remember(&owner.profile, &r.language);
                        }
                        status.set(if data.is_empty() {
                            "解码器未列出音轨".into()
                        } else {
                            format!("共 {} 条音轨", data.len())
                        });
                        rows.set(data);
                    }
                    Err(err) => status.set(err),
                }
            })
        });
    };
    view()
        .gap(px(5.0))
        .child(button_enabled(
            "查看媒体音轨",
            Btn::Secondary,
            move || busy.get(),
            move || load(None),
        ))
        .child(text(move || status.get()).text_color(muted()))
        .child(dynamic(move || {
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(rows.get().into_iter().enumerate().map(|(i, r)| {
                    let label = if r.name.is_empty() {
                        format!("音轨 {}", i + 1)
                    } else {
                        r.name
                    };
                    button_enabled(
                        format!("{label} {}", r.language),
                        if r.selected {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || busy.get(),
                        move || load(Some(r.id)),
                    )
                }))
                .into_element()
        }))
        .into_element()
}
