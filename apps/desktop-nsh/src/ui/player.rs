//! The native player: NSH Video, a drawn control bar, the episode/source
//! panel, fullscreen, keyboard ownership and automatic next episode.

use std::{rc::Rc, time::Duration};

use nsh_core::{
    desktop::WindowMode,
    element::{KeyOptions, MouseEvent, PressEvent, desktop::current_window},
    file_dialog::{FileFilter, OpenDialog},
    keymap::When,
    prelude::*,
};

use crate::{
    model::{
        Candidate, PLAYBACK_RATES, format_rate, format_time, in_intro_window, in_outro_window,
        intro_skip_target, normalize_rate,
    },
    state::{
        self, PanelTab, PlayPhase, PlayerBottomChrome, PlayerFullscreenExiting, PlayerTopChrome,
    },
    subtitles::Track,
    ui::{
        icons::{Icon, icon},
        theme::*,
        widgets::{Btn, button, chip, demo_chip},
    },
};

#[derive(Default, Clone, PartialEq)]
struct RemoteEscape(u64);
#[derive(Default, Clone, PartialEq)]
struct PlayerMenuVisible(bool);
pub(crate) fn remote_menu_visible() -> bool {
    global::<PlayerMenuVisible>().get().0
}
pub(crate) fn remote_escape() {
    global::<RemoteEscape>().update(|n| n.0 = n.0.wrapping_add(1));
}

#[derive(Clone, Default, PartialEq)]
struct HeldRate(Option<u64>);
pub(crate) fn stage_rate(local: f32) -> f32 {
    let held = global::<HeldRate>().get().0;
    let rate = if held.is_some() && held == Some(state::player().get_untracked().load_token) {
        3.0
    } else {
        local
    };
    super::pages::room_page::effective_rate(rate)
}
#[component]
pub fn PlayerPage() -> impl IntoElement {
    let player = state::player();
    let settings = state::settings();
    let window = current_window();
    let video_ref = element_ref();
    let last_remote = stored(global::<state::RemoteSeek>().get_untracked().request);
    effect(move || {
        let seek = global::<state::RemoteSeek>().get();
        if seek.request != last_remote.get() {
            last_remote.replace(seek.request);
            if seek.load == player.get_untracked().load_token {
                video_ref.seek(seek.target);
            }
        }
    });
    global::<HeldRate>().set(Default::default());
    set_interval(Duration::from_millis(200), move || {
        let p = player.get_untracked();
        if p.duration > 0.0
            && p.phase == PlayPhase::Ready
            && let Some(position) = super::pages::room_page::take_seek(p.load_token)
        {
            let position = position.min(p.duration);
            video_ref.seek(position);
            state::set_position_after_seek(position);
        }
    });
    let track_width = signal(0.0_f32);
    let seek_hover = signal(None::<f32>);
    let seek_dragging = signal(false);
    let rate_open = signal(false);
    let rate_ignore = signal(false);
    let rate_trigger = element_ref();
    let quality_trigger = element_ref();
    let quality_menu = signal(false);
    let context_at = signal(None::<(f32, f32)>);
    let restore_rate_focus = signal(false);
    let fullscreen_exiting = state::player_fullscreen_exiting();
    let top_visible = state::player_top_chrome();
    let bottom_visible = state::player_bottom_chrome();
    let subtitles = LocalSubtitles::new();
    let episode_names = super::episode_names::Labels::new();
    let comments = super::comments::Comments::new(video_ref);
    let top_token = signal(0_u64);
    let bottom_token = signal(0_u64);
    let hud_token = signal(0_u64);
    let hud_visible = signal(false);
    let hud_playing = signal(player.get_untracked().playing);
    let prev_playing = signal(player.get_untracked().playing);
    effect(move || {
        let now_playing = player.get().playing;
        if now_playing != prev_playing.get_untracked() {
            prev_playing.set(now_playing);
            hud_playing.set(now_playing);
            let token = hud_token.get_untracked().wrapping_add(1);
            hud_token.set(token);
            hud_visible.set(true);
            set_timeout(Duration::from_millis(650), move || {
                if hud_token.get_untracked() == token {
                    hud_visible.set(false);
                }
            });
        }
    });
    let wide_mode = signal(false);
    let portrait_mode = computed(move || player.get().portrait && !wide_mode.get());
    let keep_controls = move || {
        let p = player.get_untracked();
        let drawer = p.panel_open
            && (!crate::visual_preview::modern_shell()
                || p.fullscreen
                || portrait_mode.get_untracked());
        drawer || rate_open.get_untracked()
    };
    let show_top = move || {
        let token = top_token.get_untracked().wrapping_add(1);
        top_token.set(token);
        top_visible.set(PlayerTopChrome(true));
        set_timeout(Duration::from_millis(3000), move || {
            if top_token.get_untracked() == token && !keep_controls() {
                top_visible.set(PlayerTopChrome(false));
            }
        });
    };
    let show_bottom = move || {
        let token = bottom_token.get_untracked().wrapping_add(1);
        bottom_token.set(token);
        bottom_visible.set(PlayerBottomChrome(true));
        set_timeout(Duration::from_millis(3000), move || {
            if bottom_token.get_untracked() == token && !keep_controls() {
                bottom_visible.set(PlayerBottomChrome(false));
            }
        });
    };
    let show_chrome = move || {
        show_top();
        show_bottom();
    };
    let rate_was_open = signal(false);
    effect(move || {
        let open = rate_open.get();
        if rate_was_open.get_untracked() && !open {
            show_bottom();
            if !player.get_untracked().fullscreen {
                show_top();
            }
            if context_at.get_untracked().is_some() {
                context_at.set(None);
                video_ref.focus();
            } else if restore_rate_focus.get_untracked() {
                if quality_menu.get_untracked() {
                    quality_trigger.focus();
                } else {
                    rate_trigger.focus();
                }
            } else {
                video_ref.focus();
            }
            restore_rate_focus.set(false);
        }
        rate_was_open.set(open);
    });
    let hide_top = move || {
        top_token.set(top_token.get_untracked().wrapping_add(1));
        top_visible.set(PlayerTopChrome(false));
    };
    let hide_bottom = move || {
        bottom_token.set(bottom_token.get_untracked().wrapping_add(1));
        bottom_visible.set(PlayerBottomChrome(false));
    };
    let hide_chrome = move || {
        hide_top();
        hide_bottom();
    };
    let initial_chrome = signal(false);
    if !initial_chrome.get_untracked() {
        initial_chrome.set(true);
        show_chrome();
    }
    let overlay_open = move || {
        let p = player.get();
        p.panel_open || rate_open.get()
    };

    let toggle_fullscreen = {
        let window = window.clone();
        move || {
            let full = state::player().get().fullscreen;
            fullscreen_exiting.set(PlayerFullscreenExiting(full));
            let mut state = player.get();
            state.fullscreen = !full;
            player.set(state);
            window.set_mode(if full {
                WindowMode::Normal
            } else {
                WindowMode::FullScreen
            });
            video_ref.focus();
            crate::logbook::event(
                "player_fullscreen",
                serde_json::json!({"full": !full, "how": "F/button"}),
            );
            if full {
                show_chrome();
                set_timeout(Duration::from_millis(2500), hide_chrome);
            } else {
                hide_chrome();
            }
        }
    };
    let toggle_fullscreen_esc = {
        let window = window.clone();
        move || {
            if state::player().get().fullscreen {
                fullscreen_exiting.set(PlayerFullscreenExiting(true));
                window.set_mode(WindowMode::Normal);
                let mut state = player.get();
                state.fullscreen = false;
                player.set(state);
                video_ref.focus();
                crate::logbook::event(
                    "player_fullscreen",
                    serde_json::json!({"full": false, "how": "Esc"}),
                );
                show_chrome();
                set_timeout(Duration::from_millis(2500), hide_chrome);
            }
        }
    };
    let toggle_fullscreen_f = toggle_fullscreen.clone();
    on_key_with(
        "f",
        KeyOptions {
            when: When::NotEditing,
            ..Default::default()
        },
        move |_| {
            if overlay_open() || super::shell::mini_active() {
                return;
            }
            show_chrome();
            toggle_fullscreen_f();
        },
    );
    let escape = Rc::new({
        let toggle_fullscreen_esc = toggle_fullscreen_esc.clone();
        move || {
            if super::shell::mini_active() {
                super::shell::toggle_mini();
                video_ref.focus();
                return;
            }
            show_chrome();
            let p = state::player().get();
            if rate_open.get() {
                restore_rate_focus.set(true);
                rate_open.set(false);
                return;
            }
            if p.panel_open {
                let mut state = p;
                state.panel_open = false;
                player.set(state);
                video_ref.focus();
                return;
            }
            toggle_fullscreen_esc();
        }
    });
    let seen = stored(global::<RemoteEscape>().get_untracked().0);
    let remote = escape.clone();
    effect(move || {
        let id = global::<RemoteEscape>().get().0;
        if seen.get() != id {
            seen.replace(id);
            remote();
        }
    });
    effect(move || global::<PlayerMenuVisible>().set(PlayerMenuVisible(overlay_open())));
    on_key("escape", move |_| escape());
    on_key_with(
        "space",
        KeyOptions {
            when: When::NotEditing,
            for_focus: true,
            ..Default::default()
        },
        move |_| {
            if overlay_open() {
                return;
            }
            show_chrome();
            state::cancel_auto_next();
            state::toggle_play();
        },
    );
    for (key, sign, fast) in [
        ("left", -1.0, false),
        ("right", 1.0, false),
        ("shift+left", -1.0, true),
        ("shift+right", 1.0, true),
    ] {
        on_key_with(
            key,
            KeyOptions {
                when: When::NotEditing,
                for_focus: true,
                ..Default::default()
            },
            move |_| {
                if overlay_open() {
                    return;
                }
                show_chrome();
                let current = state::player().get().position;
                let duration = state::player().get().duration;
                let prefs = state::settings().get();
                let step = if fast {
                    prefs.fast_seek_seconds
                } else {
                    prefs.seek_seconds
                };
                let delta = sign * f64::from(step.clamp(1, 3600));
                let target = (current + delta).clamp(0.0, duration.max(0.0));
                video_ref.seek(target);
                state::set_position_after_seek(target);
                crate::logbook::event(
                    "player_seek_key",
                    serde_json::json!({"delta": delta, "to": target}),
                );
            },
        );
    }
    for (key, delta) in [("[", -1_i32), ("]", 1_i32)] {
        on_key_with(
            key,
            KeyOptions {
                when: When::NotEditing,
                for_focus: true,
                ..Default::default()
            },
            move |_| {
                if overlay_open() {
                    return;
                }
                show_chrome();
                state::step_playback_rate(delta);
            },
        );
    }
    for (key, delta) in [("up", 0.05_f32), ("down", -0.05_f32)] {
        on_key_with(
            key,
            KeyOptions {
                when: When::NotEditing,
                for_focus: true,
                ..Default::default()
            },
            move |_| {
                if overlay_open() {
                    return;
                }
                show_chrome();
                let volume = (settings.get().volume + delta).clamp(0.0, 1.0);
                state::update_settings(|settings| settings.volume = volume);
                let mut p = player.get();
                p.muted = false;
                player.set(p);
                state::toast(
                    format!("音量 {}%", (volume * 100.0).round() as i32),
                    state::ToastTone::Info,
                );
                crate::logbook::event(
                    "player_volume_key",
                    serde_json::json!({"volume": volume, "delta": delta}),
                );
            },
        );
    }
    // F11 is the runner's reserved native fullscreen key; follow the actual
    // window state so the header disappears for it too.
    effect({
        let window = window.clone();
        move || {
            if let Some(state_) = window.state() {
                let is_full = state_.mode == WindowMode::FullScreen;
                let exiting = fullscreen_exiting.get_untracked().0;
                let mut state = player.get();
                if is_full {
                    if !state.fullscreen && !exiting {
                        state.fullscreen = true;
                        player.set(state);
                    }
                } else {
                    fullscreen_exiting.set(PlayerFullscreenExiting(false));
                    if state.fullscreen {
                        let window = window.clone();
                        set_timeout(Duration::from_millis(450), move || {
                            if window.state().map(|state| state.mode)
                                != Some(WindowMode::FullScreen)
                            {
                                let mut state = player.get();
                                if state.fullscreen {
                                    state.fullscreen = false;
                                    player.set(state);
                                }
                            }
                        });
                    }
                }
            }
        }
    });
    cleanup({
        let window = window.clone();
        move || {
            if state::player().get().fullscreen {
                window.set_mode(WindowMode::Normal);
            }
            // Closing or leaving the player must not lose the last seconds
            // of progress that the old per-tick save used to write.
            state::save_progress(false);
        }
    });
    spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        video_ref.focus();
    });

    let fullscreen = computed(move || player.get().fullscreen);
    let panel_open = computed(move || player.get().panel_open);
    let source = computed(move || player.get().url());
    let next_prefetch = computed(move || {
        let p = player.get();
        let settings = state::settings().get();
        if !settings.precache_next
            || !p.playing
            || p.duration <= 0.0
            || p.duration - p.position > 45.0
        {
            return None;
        }
        p.adjacent(true)
            .and_then(|index| p.queue.get(index))
            .map(|q| (p.load_token, q.url.clone(), settings.buffer_strategy))
    });
    effect(move || {
        let Some((_, url, strategy)) = next_prefetch.get() else {
            return;
        };
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let active = stop.clone();
        cleanup(move || stop.store(true, std::sync::atomic::Ordering::Release));
        spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                crate::relay::prepare(&url, strategy.segments(), &active)
            })
            .await;
        });
    });
    let video_playing = computed(move || player.get().playing);
    let video_muted = computed(move || player.get().muted);
    let _auto_tick = set_interval(Duration::from_millis(1000), move || {
        let p = state::player().get();
        let Some(remaining) = p.auto_in else {
            return;
        };
        if p.auto_token == 0 || state::route() != crate::state::Route::Player {
            return;
        }
        let mut next = p;
        if remaining == 0 {
            next.auto_in = None;
            state::player().set(next);
            state::next_episode(true);
        } else {
            next.auto_in = Some(remaining - 1);
            state::player().set(next);
        }
    });
    let trace = computed(move || player.get().trace.clone());
    let title = self_title();
    let current_episode = computed(move || {
        let p = player.get();
        p.current()
            .map(|item| item.title.clone())
            .unwrap_or_default()
    });
    let source_name = computed(move || {
        player
            .get()
            .trace
            .as_ref()
            .map(|trace| trace.source_name.clone())
            .unwrap_or_default()
    });
    let swipe_start = signal(None::<(u32, f32, f32)>);
    let wheel_distance = signal(0f32);
    let wheel_time = signal(0u64);
    let last_jump = signal(0u64);
    let change_episode = move |next: bool| {
        let now = nsh_core::time::unix_ms() as u64;
        if !portrait_mode.get_untracked()
            || overlay_open()
            || now.saturating_sub(last_jump.get_untracked()) < 550
        {
            return;
        }
        let p = player.get_untracked();
        if let Some(index) = p.adjacent(next) {
            last_jump.set(now);
            state::save_progress(false);
            state::cancel_auto_next();
            state::play_index(index, true);
        }
    };
    let click_token = signal(0_u64);
    let press_at = signal(0_u64);
    let press_x = signal(0.0_f32);
    let press_y = signal(0.0_f32);
    let video_click = std::rc::Rc::new(move |event: &PressEvent| {
        if (nsh_core::time::unix_ms() as u64).saturating_sub(last_jump.get_untracked()) < 350 {
            return;
        }
        video_ref.focus();
        if rate_open.get_untracked() {
            rate_open.set(false);
            return;
        }
        let now = nsh_core::time::unix_ms() as u64;
        let dx = (event.position.x.0 - press_x.get()).abs();
        let dy = (event.position.y.0 - press_y.get()).abs();
        let double = event.clicks >= 2
            || (press_at.get() != 0
                && now.saturating_sub(press_at.get()) <= 300
                && dx <= 8.0
                && dy <= 8.0);
        crate::logbook::event(
            "video_press",
            serde_json::json!({
                "clicks": event.clicks,
                "double": double,
                "dx": dx,
                "dy": dy,
                "since_ms": if press_at.get() == 0 { 0 } else { now.saturating_sub(press_at.get()) },
            }),
        );
        if double {
            press_at.set(0);
            click_token.set(click_token.get().wrapping_add(1));
            toggle_fullscreen();
            return;
        }
        press_at.set(now);
        press_x.set(event.position.x.0);
        press_y.set(event.position.y.0);
        let token = click_token.get().wrapping_add(1);
        click_token.set(token);
        set_timeout(Duration::from_millis(320), move || {
            if click_token.get() == token {
                state::cancel_auto_next();
                state::toggle_play();
            }
        });
    });
    let portrait_width = move || {
        let size = nsh_core::element::window();
        let stage_height = (size.height.0 - 56.0 - 64.0).max(160.0);
        (stage_height * 9.0 / 16.0).min((size.width.0 - 48.0).max(160.0))
    };
    let media_generation = computed(move || player.get().load_token);
    let make_video = std::rc::Rc::new(move || {
        let video_click = video_click.clone();
        let generation = media_generation.get();
        let current_media = move || {
            state::route() == state::Route::Player
                && player.get_untracked().load_token == generation
        };
        video(source.get_untracked())
            .element_ref(&video_ref)
            .w_full()
            .h_full()
            .bg(STAGE)
            .object_fit(move||subtitles.fit.get())
            .scale_x(move||if subtitles.mirror.get(){-1.0_f32}else{1.0_f32})
            .paused(move || !video_playing.get())
            .muted(move || video_muted.get())
            .volume(move || settings.get().volume)
            .rate(move || stage_rate(normalize_rate(settings.get().playback_rate)))
            .focusable(true)
        .focus_visible(keyboard_focus)
            .on_focus(move || {
                crate::logbook::event("player_focus", serde_json::json!("video"));
            })
            .test_id("video-stage")
            .long_press_delay(500.0)
            .on_long_press(move || {
                if current_media() && player.get_untracked().playing && !overlay_open() {
                    click_token.set(click_token.get().wrapping_add(1));
                    global::<HeldRate>().set(HeldRate(Some(generation)));
                    show_bottom();
                }
            })
            .on_press_up(move ||global::<HeldRate>().set(Default::default()))
            .on_blur(move ||global::<HeldRate>().set(Default::default()))
            .on_press(move |event: &PressEvent| video_click(event))
            .on_load_start(move || {
                if !current_media() { return; }
                crate::logbook::event(
                    "video_load_start",
                    serde_json::json!({"url": crate::logbook::safe_url(&state::player().get().url())}),
                );
                #[cfg(moontv_trial_media)]
                crate::media_tracks::apply_preload(&player.get_untracked().url(), settings.get_untracked().buffer_strategy);
                state::observe_buffering(true);
            })
            .on_load(move |info: &VideoInfo| {
                if !current_media() { return; }
                #[cfg(moontv_trial_media)]
                crate::anime4k::apply(&player.get_untracked().url(),settings.get_untracked().anime4k_scale);
                state::observe_meta(info.duration as f64);
                if info.size.width.0>0 && info.size.height.0>0{subtitles.video_size.set((info.size.width.0 as u32,info.size.height.0 as u32));}
                if let Some((id,target))=player.get_untracked().pending_media_seek && id==generation && target>0.0 {
                    video_ref.seek(target);
                }
                #[cfg(moontv_trial_media)]
                {
                    let p=player.get_untracked();let url=p.url();
                    let language=crate::media_tracks::preference(&state::session().get_untracked().profile);
                    spawn(async move {
                        if let Ok(rows)=crate::media_tracks::tracks(&url,None,language).await && current_media(){
                            crate::logbook::event("audio_tracks",serde_json::json!({"count":rows.len(),"selected":rows.iter().find(|r|r.selected).map(|r|r.id)}));
                        }
                    });
                }
                crate::logbook::event(
                    "player_load",
                    serde_json::json!({
                        "duration": info.duration,
                        "reported_size": format!("{:?}", info.size),
                        "url": crate::logbook::safe_url(&state::player().get().url()),
                    }),
                );
            })
            .on_progress(move |progress: &VideoProgress| {
                if !current_media() { return; }
                let p=player.get_untracked();
                if let Some((id,target))=p.pending_media_seek && id==generation {
                    if (progress.current_time as f64-target).abs()>1.0 && p.resume_attempts<3 {
                        player.update(|s|s.resume_attempts+=1);
                        video_ref.seek(target);
                        return;
                    }
                    player.update(|s|s.pending_media_seek=None);
                }
                state::observe_progress(progress.current_time as f64, progress.duration as f64);
                let token = state::player().get().load_token;
                maybe_resume(video_ref, token, progress);
                maybe_auto_skip_intro(video_ref, progress);
            })
            .on_buffer(move |buffering: &bool| {
                if !current_media() { return; }
                state::observe_buffering(*buffering);
            })
            .on_error(move |message: &str| {
                if !current_media() { return; }
                state::observe_error(message);
            })
            .on_end(move || {
                if !current_media() { return; }
                if state::player().get().phase != PlayPhase::Ended {
                    state::observe_end();
                }
            })
            .into_element()
    });
    let trial = crate::visual_preview::modern_shell();
    let docked_rail_w = move || {
        if trial
            && panel_open.get()
            && !super::shell::mini_active()
            && !fullscreen.get()
            && !portrait_mode.get()
        {
            player_rail_width()
        } else {
            0.0
        }
    };
    let portrait_margin = move || {
        if portrait_mode.get() {
            ((nsh_core::element::window().width.0 - portrait_width()) * 0.5).max(0.0)
        } else {
            0.0
        }
    };
    let stage = view()
        .flex_1()
        .min_h(px(0.))
        .ml(move || px(portrait_margin()))
        .mr(move || px(docked_rail_w() + portrait_margin()))
        .relative()
        .bg(STAGE)
        .on_context_menu(move |event: &nsh_core::ContextMenuEvent| {
            if trial && !super::shell::mini_active() {
                context_at.set(Some((event.page_position.x.0, event.page_position.y.0)));
                rate_open.set(true);
            }
        })
        .on_wheel(move |e: &nsh_core::element::WheelEvent| {
            if !portrait_mode.get_untracked() || overlay_open() || e.modifiers != Default::default()
            {
                return;
            }
            let delta = e.delta.points(nsh_core::geometry::Points(16.));
            if delta.y.0.abs() <= delta.x.0.abs() {
                return;
            }
            let now = nsh_core::time::unix_ms() as u64;
            let mut total = wheel_distance.get_untracked();
            if now.saturating_sub(wheel_time.get_untracked()) > 160
                || total.signum() != delta.y.0.signum()
            {
                total = 0.;
            }
            total += delta.y.0;
            wheel_time.set(now);
            if total.abs() >= 32. {
                change_episode(total > 0.);
                total = 0.;
            }
            wheel_distance.set(total);
        })
        .on_touch(move |e: &nsh_core::element::TouchEvent| {
            use nsh_core::TouchPhase;
            if !portrait_mode.get_untracked() || overlay_open() || e.points.len() != 1 {
                swipe_start.set(None);
                return;
            }
            let point = &e.points[0];
            match e.phase {
                TouchPhase::Start => {
                    swipe_start.set(Some((point.id, point.page.x.0, point.page.y.0)))
                }
                TouchPhase::End => {
                    if let Some((id, x, y)) = swipe_start.get_untracked() {
                        let dy = point.page.y.0 - y;
                        if id == point.id
                            && dy.abs() >= 65.
                            && dy.abs() > (point.page.x.0 - x).abs() * 1.4
                        {
                            change_episode(dy < 0.);
                        }
                    }
                    swipe_start.set(None);
                }
                TouchPhase::Cancel => swipe_start.set(None),
                TouchPhase::Move => {}
            }
        })
        .child(dynamic({
            let make_video = make_video.clone();
            move || {
                if source.get().is_empty() {
                    loading_stage()
                } else {
                    make_video()
                }
            }
        }))
        .child(comments.overlay())
        .child(bitmap_overlay(subtitles))
        .child(styled_overlay(subtitles))
        .child(subtitle_overlay(subtitles, false))
        .child(overlays(video_ref))
        .into_element();
    view()
        .flex_1()
        .h_full()
        .bg(if trial { STAGE.into() } else { bg() })
        .relative()
        .flex_col()
        .on_mouse_move(move |event: &MouseEvent| {
            if state::player().get().fullscreen {
                let height = nsh_core::element::window().height.0;
                if event.position.y.0 <= 72.0 {
                    hide_bottom();
                    show_top();
                } else if event.position.y.0 >= height - 110.0 {
                    hide_top();
                    show_bottom();
                }
            } else {
                show_chrome();
            }
        })
        .on_press(move |_: &PressEvent| {
            if rate_open.get() {
                if rate_ignore.get() {
                    rate_ignore.set(false);
                } else {
                    rate_open.set(false);
                }
            }
        })
        .child(stage)
        .child(when(
            move || trial && !super::shell::mini_active(),
            move || {
                view()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right(move || px(docked_rail_w()))
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .z_index(26)
                    .opacity(move || if hud_visible.get() { 1.0_f32 } else { 0.0_f32 })
                    .scale(move || if hud_visible.get() { 1.0_f32 } else { 0.88_f32 })
                    .transition_all()
                    .duration(|| {
                        if crate::visual_preview::motion_enabled() {
                            160.0_f32
                        } else {
                            0.0_f32
                        }
                    })
                    .ease_out()
                    .child(
                        view()
                            .size(px(62.0))
                            .rounded_full()
                            .bg(alpha(0x000000, 0.56))
                            .border_1()
                            .border_color(alpha(0xffffff, 0.16))
                            .items_center()
                            .justify_center()
                            .child(dynamic(move || {
                                icon(
                                    if hud_playing.get() {
                                        Icon::Play
                                    } else {
                                        Icon::Pause
                                    },
                                    26.0,
                                    || rgb(0xffffff),
                                )
                            })),
                    )
            },
        ))
        .child(when(super::shell::mini_active, move || {
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .h(px(35.0))
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .bg(surface().opacity(0.94))
                .z_index(90)
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .window_drag(true)
                        .justify_center()
                        .child(
                            text("MoonTVPlus")
                                .text_color(text_color())
                                .number_of_lines(1),
                        ),
                )
                .child(dynamic(move || {
                    button(
                        if player.get().playing {
                            "暂停"
                        } else {
                            "播放"
                        },
                        Btn::Ghost,
                        state::toggle_play,
                    )
                }))
                .child(button("还原窗口", Btn::Secondary, move || {
                    super::shell::toggle_mini();
                    video_ref.focus();
                }))
        }))
        .child({
            let header = view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(move || px(docked_rail_w()))
                .h(px(56.0))
                .px(px(16.0))
                .flex_row()
                .items_center()
                .gap(px(12.0));
            let header = if trial {
                header
                    .bg_linear_to_b()
                    .gradient_from(alpha(0x000000, 0.78))
                    .gradient_to(alpha(0x000000, 0.0))
            } else {
                header.bg(surface()).border_b_1().border_b_color(line())
            };
            header
                .opacity(move || {
                    if top_visible.get().0 && !super::shell::mini_active() {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .transition_opacity()
                .duration(move || {
                    if crate::visual_preview::motion_enabled() {
                        180.0
                    } else {
                        0.0_f32
                    }
                })
                .ease_out()
                .pointer_events(move || {
                    if top_visible.get().0 && !super::shell::mini_active() {
                        PointerEvents::Auto
                    } else {
                        PointerEvents::None
                    }
                })
                .overflow_hidden()
                .child(if trial {
                    view()
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("返回".to_owned())
                        .hover(|s| s.bg(alpha(0xFFFFFF, 0.14)))
                        .on_press({
                            let window = window.clone();
                            move || {
                                if state::player().get().fullscreen {
                                    window_clone_mode(window.clone(), WindowMode::Normal);
                                }
                                state::leave_player();
                            }
                        })
                        .child(icon(Icon::ChevronLeft, 16.0, || rgb(0xF2F2F5)))
                        .child(
                            text("返回")
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xF2F2F5)),
                        )
                        .into_element()
                } else {
                    button("返回".to_owned(), Btn::Ghost, move || {
                        if state::player().get().fullscreen {
                            window_clone_mode(window.clone(), WindowMode::Normal);
                        }
                        state::leave_player();
                    })
                })
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .flex_col()
                        .justify_center()
                        .gap(px(1.0))
                        .child(
                            text(move || title.clone())
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if trial {
                                    rgb(0xF5F5F7).into()
                                } else {
                                    text_color()
                                })
                                .number_of_lines(1),
                        )
                        .child(
                            text(move || {
                                format!("{} · {}", current_episode.get(), source_name.get())
                            })
                            .text_size(px(10.5))
                            .text_color(if trial {
                                alpha(0xffffff, 0.72)
                            } else {
                                muted()
                            })
                            .number_of_lines(1),
                        ),
                )
                .child(when(
                    move || !fullscreen.get() && !portrait_mode.get(),
                    move || {
                        if trial {
                            view()
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .items_center()
                                .justify_center()
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Button)
                                .label("小窗播放".to_owned())
                                .hover(|s| s.bg(alpha(0xffffff, 0.14)))
                                .on_press(super::shell::toggle_mini)
                                .child(
                                    text("小窗播放")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(0xF2F2F5)),
                                )
                                .into_element()
                        } else {
                            button("小窗播放", Btn::Ghost, super::shell::toggle_mini)
                        }
                    },
                ))
                .child(dynamic(move || {
                    let is_demo = trace
                        .get()
                        .as_ref()
                        .is_some_and(|trace| trace.source.starts_with("demo-"));
                    if is_demo {
                        demo_chip()
                    } else {
                        view().into_element()
                    }
                }))
                .child(when(
                    move || player.get().portrait,
                    move || {
                        dynamic(move || {
                            button(
                                if wide_mode.get() {
                                    "切回竖屏"
                                } else {
                                    "切到普通播放"
                                },
                                Btn::Ghost,
                                move || wide_mode.update(|v| *v = !*v),
                            )
                        })
                    },
                ))
                .child(dynamic(move || {
                    let notice = player.get().notice;
                    if notice.is_empty() {
                        view().into_element()
                    } else {
                        view()
                            .h(px(24.0))
                            .max_w(px(260.0))
                            .px(px(9.0))
                            .rounded_full()
                            .bg(demo_tint())
                            .border_1()
                            .border_color(accent_border(0.32))
                            .items_center()
                            .child(
                                text(notice)
                                    .text_size(px(10.5))
                                    .text_color(accent())
                                    .number_of_lines(1),
                            )
                            .into_element()
                    }
                }))
        })
        .child({
            view()
                .absolute()
                .left(px(0.0))
                .right(move || px(docked_rail_w()))
                .bottom(px(0.0))
                .opacity(move || {
                    if bottom_visible.get().0 && !super::shell::mini_active() {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .transition_opacity()
                .duration(move || {
                    if crate::visual_preview::motion_enabled() {
                        180.0
                    } else {
                        0.0_f32
                    }
                })
                .ease_out()
                .pointer_events(move || {
                    if bottom_visible.get().0 && !super::shell::mini_active() {
                        PointerEvents::Auto
                    } else {
                        PointerEvents::None
                    }
                })
                .child(control_bar(
                    video_ref,
                    track_width,
                    seek_hover,
                    seek_dragging,
                    rate_open,
                    MenuButtons {
                        ignore: rate_ignore,
                        rate: rate_trigger,
                        quality: quality_trigger,
                        quality_menu,
                    },
                    false,
                ))
        })
        .child(when(
            move || {
                trial && !super::shell::mini_active() && !fullscreen.get() && !portrait_mode.get()
            },
            move || {
                view()
                    .absolute()
                    .right(move || px(docked_rail_w()))
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .z_index(28)
                    .child(
                        view()
                            .w(px(20.0))
                            .h(px(56.0))
                            .rounded_l(px(8.0))
                            .bg(alpha(0x1E1E22, 0.78))
                            .border_1()
                            .border_color(alpha(0xffffff, 0.14))
                            .items_center()
                            .justify_center()
                            .pointer_events(PointerEvents::Auto)
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label(move || {
                                if panel_open.get() {
                                    "收起选集侧栏"
                                } else {
                                    "展开选集侧栏"
                                }
                            })
                            .hover(|s| s.bg(alpha(0x3C3C42, 0.92)))
                            .on_press(move || {
                                state::player().update(|p| p.panel_open = !p.panel_open);
                            })
                            .child(icon(
                                if panel_open.get() {
                                    Icon::ChevronRight
                                } else {
                                    Icon::ChevronLeft
                                },
                                14.0,
                                || rgb(0xF2F2F5),
                            )),
                    )
            },
        ))
        .child(dynamic(move || {
            if !rate_open.get() {
                return view().into_element();
            }
            view()
                .absolute()
                .inset_0()
                .z_index(65)
                .pointer_events(PointerEvents::Auto)
                .on_press(move || {
                    rate_ignore.set(false);
                    rate_open.set(false);
                })
                .into_element()
        }))
        .child(rate_popover(
            rate_open,
            quality_menu,
            context_at,
            panel_open,
            fullscreen,
            portrait_mode,
        ))
        .child(dynamic(move || {
            if !fullscreen.get() {
                return view().into_element();
            }
            view()
                .absolute()
                .top(px(14.0))
                .right(px(16.0))
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(raised())
                .opacity(move || {
                    if top_visible.get().0 && !super::shell::mini_active() {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .pointer_events(PointerEvents::None)
                .child(
                    text("Esc 退出全屏".to_owned())
                        .text_size(px(10.0))
                        .text_color(muted()),
                )
                .into_element()
        }))
        .child(dynamic(move || {
            if !panel_open.get() || (trial && !fullscreen.get() && !portrait_mode.get()) {
                return view().into_element();
            }
            view()
                .absolute()
                .top(px(56.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(100.0))
                .z_index(20)
                .on_press(move |_: &PressEvent| {
                    let mut state = player.get();
                    state.panel_open = false;
                    player.set(state);
                })
                .into_element()
        }))
        .child(panel(
            panel_open,
            player,
            subtitles,
            comments,
            episode_names,
        ))
        .into_element()
}

fn player_rail_width() -> f32 {
    (window().width.0 * 0.245).clamp(258.0, 390.0)
}

fn self_title() -> String {
    let p = state::player().get();
    p.trace
        .as_ref()
        .map(|trace| trace.title.clone())
        .unwrap_or_else(|| p.current_title())
}

fn loading_stage() -> AnyElement {
    dynamic(move || {
        let trace = state::player().get().trace;
        let poster = trace
            .as_ref()
            .map(|trace| trace.poster.clone())
            .unwrap_or_default();
        let title = trace
            .as_ref()
            .map(|trace| trace.title.clone())
            .unwrap_or_default();
        view()
            .absolute()
            .inset_0()
            .bg(bg())
            .children((!poster.is_empty()).then(|| {
                image(poster)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
                    .opacity(0.32_f32)
            }))
            .child(view().absolute().inset_0().bg(bg().opacity(0.86)))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child({
                        let spin_wrap = view().child(icon(
                            match super::site_art::current().loading.as_str() {
                                "grid" => Icon::Grid,
                                "talisman" => Icon::Moon,
                                _ => Icon::Refresh,
                            },
                            28.0,
                            accent,
                        ));
                        if crate::visual_preview::motion_enabled() {
                            spin_wrap.animate_spin()
                        } else {
                            spin_wrap
                        }
                    })
                    .child(
                        text("正在加载剧集…")
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_color()),
                    )
                    .child(
                        text(title)
                            .text_size(px(11.5))
                            .text_color(muted())
                            .number_of_lines(1),
                    )
                    .child(
                        view()
                            .w(px(180.0))
                            .h(px(4.0))
                            .rounded_full()
                            .bg(border())
                            .overflow_hidden()
                            .child({
                                let bar = view().w(px(76.0)).h_full().rounded_full().bg(accent());
                                if crate::visual_preview::motion_enabled() {
                                    bar.animate_pulse()
                                } else {
                                    bar
                                }
                            }),
                    )
                    .child(
                        text("封面与进度已就绪；正在取回片源与剧集")
                            .text_size(px(10.5))
                            .text_color(faint()),
                    ),
            )
            .into_element()
    })
    .into_element()
}

fn window_clone_mode(window: nsh_core::element::desktop::WindowRef, mode: WindowMode) {
    window.set_mode(mode);
    let mut state = state::player().get();
    state.fullscreen = false;
    state::player().set(state);
}

fn control_icon(name: Icon, label: &'static str, on_press: impl Fn() + 'static) -> AnyElement {
    view()
        .size(px(32.0))
        .rounded(px(7.0))
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(|s| s.bg(hover()))
        .on_press(on_press)
        .child(icon(name, 17.0, muted))
        .into_element()
}

fn favorite_button() -> AnyElement {
    dynamic(move || {
        let Some(candidate) = state::trace_candidate() else {
            return view().into_element();
        };
        let saved = state::library().get().is_favorite(&candidate.key());
        let trial = crate::visual_preview::modern_shell();
        view()
            .h(px(30.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .focusable(true)
            .focus_visible(keyboard_focus)
            .role(AccessibilityRole::Button)
            .label(if saved {
                "已收藏".to_owned()
            } else {
                "收藏".to_owned()
            })
            .hover(move |s| {
                s.bg(if trial {
                    alpha(0xffffff, 0.14)
                } else {
                    hover()
                })
            })
            .on_press(move || state::toggle_favorite(&candidate))
            .child(icon(Icon::Bookmark, 14.0, move || {
                if saved {
                    accent()
                } else if trial {
                    rgb(0xF2F2F5).into()
                } else {
                    muted()
                }
            }))
            .child(
                text(if saved {
                    "已收藏".to_owned()
                } else {
                    "收藏".to_owned()
                })
                .text_size(px(10.5))
                .text_color(if saved {
                    accent()
                } else if trial {
                    rgb(0xF2F2F5).into()
                } else {
                    muted()
                }),
            )
            .into_element()
    })
}

fn maybe_resume(video: ElementRef, token: u64, progress: &VideoProgress) {
    let player = state::player();
    let p = player.get();
    if p.load_token != token || p.resume_done {
        return;
    }
    if p.resume_at <= 3.0 {
        let mut next = p;
        next.resume_done = true;
        player.set(next);
        return;
    }
    let duration = if progress.duration > 0.0 {
        progress.duration as f64
    } else {
        p.duration
    };
    if duration <= 0.0 {
        return;
    }
    if p.resume_at >= duration - 2.0 {
        // Too close to the end to resume; replay from the start.
        let mut next = p;
        next.resume_done = true;
        player.set(next);
        return;
    }
    let current = progress.current_time as f64;
    // Seek once, after playback is demonstrably running; early seeks during
    // metadata loading are ignored by the native engine. The flag lives in
    // player state because the page can re-render on every progress tick.
    if p.resume_attempts == 0 {
        if current >= 1.5 {
            let target = p.resume_at;
            video.seek(target);
            let mut next = p;
            next.resume_attempts = 1;
            player.set(next);
            crate::logbook::event(
                "player_resume_seek",
                serde_json::json!({"at": target, "time": current}),
            );
        }
        return;
    }
    // Confirm against observed playback time, not against the intent to seek.
    if current >= p.resume_at - 0.75 && current <= p.resume_at + 2.0 {
        let mut next = p;
        next.resume_done = true;
        let resumed_at = next.resume_at;
        player.set(next);
        state::toast(
            format!("已从上次 {} 继续", format_time(resumed_at)),
            state::ToastTone::Success,
        );
        crate::logbook::event(
            "player_resume",
            serde_json::json!({"at": resumed_at, "time": current, "ok": true}),
        );
    }
}

fn maybe_auto_skip_intro(video: ElementRef, progress: &VideoProgress) {
    let settings = state::settings().get();
    let p = state::player().get();
    let intro = p.work_skips.intro.unwrap_or(settings.intro_seconds);
    let duration = if progress.duration > 0.0 {
        progress.duration as f64
    } else {
        p.duration
    };
    let position = progress.current_time as f64;
    if intro > 0.0 && p.phase == PlayPhase::Ready {
        state::note_intro_probe(position, duration);
    }
    if !settings.auto_skip_intro {
        return;
    }
    if p.phase != PlayPhase::Ready || p.intro_skipped {
        return;
    }
    let Some(target) = intro_skip_target(duration, intro) else {
        // A configured window longer than the episode can never apply; say so
        // once instead of silently doing nothing.
        if intro > 0.0 && duration > 0.0 && !p.intro_skipped {
            state::mark_intro_skipped();
            state::toast("片头秒数超过本集片长，本次未跳过", state::ToastTone::Info);
            crate::logbook::event(
                "player_skip_intro_ignored",
                serde_json::json!({
                    "intro": intro,
                    "duration": duration,
                }),
            );
        }
        return;
    };
    if !p.resume_done && p.resume_at > target {
        // Resume is already past the intro; do not jump backwards to the
        // intro edge and strand the user there.
        return;
    }
    if !in_intro_window(position, duration, intro) {
        return;
    }
    state::mark_intro_skipped();
    video.seek(target);
    state::set_position_after_seek(target);
    state::toast("已自动跳过片头", state::ToastTone::Success);
    crate::logbook::event(
        "player_skip_intro",
        serde_json::json!({"to": target, "auto": true}),
    );
}

fn overlays(video: ElementRef) -> AnyElement {
    let player = state::player();
    let phase = computed(move || player.get().phase);
    let error = computed(move || player.get().error.clone());
    let auto_in = computed(move || player.get().auto_in);
    let buffering = computed(move || player.get().buffering);
    let panel_open = computed(move || player.get().panel_open);
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            if phase.get() == PlayPhase::Loading && !panel_open.get() {
                return view()
                    .absolute()
                    .left(px(16.0))
                    .bottom(px(16.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(raised())
                    .child(
                        text("正在加载原生媒体…".to_owned())
                            .text_size(px(10.5))
                            .text_color(muted()),
                    )
                    .into_element();
            }
            view().into_element()
        }))
        .child(dynamic(move || {
            if !buffering.get() || phase.get() != PlayPhase::Ready {
                return view().into_element();
            }
            view()
                .absolute()
                .left(px(16.0))
                .bottom(px(16.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .bg(raised())
                .child(
                    text("缓冲中…".to_owned())
                        .text_size(px(10.0))
                        .text_color(muted()),
                )
                .into_element()
        }))
        .child(dynamic(move || {
            if phase.get() != PlayPhase::Failed {
                return view().into_element();
            }
            view()
                .absolute()
                .inset_0()
                .bg(alpha(0x000000, 0.78))
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    view()
                        .p(px(22.0))
                        .rounded(px(RADIUS_CARD))
                        .bg(surface())
                        .border_1()
                        .border_color(danger_border(0.35))
                        .max_w(px(520.0))
                        .gap(px(11.0))
                        .items_center()
                        .pointer_events(PointerEvents::Auto)
                        .child(icon(Icon::Alert, 26.0, danger))
                        .child(
                            text("播放没有完成".to_owned())
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_color()),
                        )
                        .child(
                            text(move || error.get())
                                .text_size(px(11.5))
                                .text_color(muted())
                                .line_height(nsh_core::LineHeight::Multiple(1.55))
                                .text_center(),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(7.0))
                                .child(button("重试".to_owned(), Btn::Primary, {
                                    let video = video;
                                    move || {
                                        state::retry();
                                        video.focus();
                                    }
                                }))
                                .child(button("换源".to_owned(), Btn::Secondary, move || {
                                    let mut state = state::player().get();
                                    state.panel_open = true;
                                    state.panel_tab = PanelTab::Sources;
                                    state::player().set(state);
                                }))
                                .child(button(
                                    "返回详情".to_owned(),
                                    Btn::Ghost,
                                    state::leave_player,
                                )),
                        ),
                )
                .into_element()
        }))
        .child(dynamic(move || {
            if phase.get() != PlayPhase::Ended {
                return view().into_element();
            }
            if let Some(seconds) = auto_in.get() {
                return view()
                    .absolute()
                    .right(px(18.0))
                    .bottom(px(18.0))
                    .p(px(16.0))
                    .rounded(px(RADIUS_CARD))
                    .bg(surface())
                    .border_1()
                    .border_color(accent_border(0.4))
                    .gap(px(8.0))
                    .pointer_events(PointerEvents::Auto)
                    .child(
                        text("即将播放下一集".to_owned())
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_color()),
                    )
                    .child(
                        text(format!("{seconds} 秒后自动继续"))
                            .text_size(px(11.0))
                            .text_color(muted()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(button("立即播放".to_owned(), Btn::Primary, || {
                                state::next_episode(false)
                            }))
                            .child(button(
                                "取消".to_owned(),
                                Btn::Ghost,
                                state::cancel_auto_next,
                            )),
                    )
                    .into_element();
            }
            let can_next = state::player().get().can_next();
            view()
                .absolute()
                .inset_0()
                .bg(alpha(0x000000, 0.4))
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::Auto)
                .child(
                    view()
                        .p(px(20.0))
                        .rounded(px(RADIUS_CARD))
                        .bg(surface())
                        .border_1()
                        .border_color(border())
                        .gap(px(9.0))
                        .items_center()
                        .child(
                            text("本集结束".to_owned())
                                .text_size(px(17.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_color()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(6.0))
                                .child(if can_next {
                                    button("下一集".to_owned(), Btn::Primary, || {
                                        state::next_episode(false)
                                    })
                                } else {
                                    text("已是最后一集").text_color(muted()).into_element()
                                })
                                .child(button(
                                    "重播".to_owned(),
                                    Btn::Secondary,
                                    state::toggle_play,
                                ))
                                .child(button("选集".to_owned(), Btn::Ghost, move || {
                                    let mut state = state::player().get();
                                    state.panel_open = true;
                                    state.panel_tab = PanelTab::Episodes;
                                    state::player().set(state);
                                })),
                        ),
                )
                .into_element()
        }))
        .child(skip_prompt(video))
        .into_element()
}

fn skip_prompt(video: ElementRef) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let box_view = if trial {
        view()
            .absolute()
            .left(px(20.0))
            .bottom(px(90.0))
            .pointer_events(PointerEvents::Auto)
    } else {
        view()
            .absolute()
            .right(px(18.0))
            .bottom(px(18.0))
            .pointer_events(PointerEvents::Auto)
    };
    box_view
        .child(dynamic(move || {
            let p = state::player().get();
            let settings = state::settings().get();
            if p.phase != PlayPhase::Ready {
                return view().into_element();
            }
            if !p.intro_skipped
                && in_intro_window(
                    p.position,
                    p.duration,
                    p.work_skips.intro.unwrap_or(settings.intro_seconds),
                )
                && let Some(target) = intro_skip_target(
                    p.duration,
                    p.work_skips.intro.unwrap_or(settings.intro_seconds),
                )
            {
                if trial {
                    return view()
                        .h(px(30.0))
                        .px(px(13.0))
                        .rounded_full()
                        .bg(rail_bg())
                        .border_1()
                        .border_color(accent())
                        .items_center()
                        .justify_center()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("跳过片头".to_owned())
                        .hover(|s| s.bg(rail_panel()))
                        .on_press(move || {
                            video.seek(target);
                            state::set_position_after_seek(target);
                            state::mark_intro_skipped();
                            crate::logbook::event(
                                "player_skip_intro",
                                serde_json::json!({"to": target, "auto": false}),
                            );
                        })
                        .child(
                            text("跳过片头")
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_color()),
                        )
                        .into_element();
                }
                return button("跳过片头", Btn::Secondary, move || {
                    video.seek(target);
                    state::set_position_after_seek(target);
                    state::mark_intro_skipped();
                    crate::logbook::event(
                        "player_skip_intro",
                        serde_json::json!({"to": target, "auto": false}),
                    );
                })
                .into_element();
            }
            if p.can_next()
                && in_outro_window(
                    p.position,
                    p.duration,
                    p.work_skips.outro.unwrap_or(settings.outro_seconds),
                )
            {
                return button("下一集", Btn::Secondary, move || {
                    state::cancel_auto_next();
                    state::next_episode(false);
                })
                .into_element();
            }
            view().into_element()
        }))
        .into_element()
}

fn rate_options(close: Signal<bool>) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    dynamic(move || {
        let current = stage_rate(normalize_rate(state::settings().get().playback_rate));
        if trial {
            return view()
                .flex_col()
                .gap(px(4.0))
                .children(PLAYBACK_RATES.iter().copied().rev().map(move |rate| {
                    let active = (rate - current).abs() < 0.001;
                    view()
                        .w_full()
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded(px(8.0))
                        .bg(if active {
                            alpha(0x3C3C3C, 1.0)
                        } else {
                            alpha(0x000000, 0.0)
                        })
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label(format!("播放速度 {}", format_rate(rate)))
                        .accessibility_state(AccessibilityState {
                            selected: active,
                            ..Default::default()
                        })
                        .hover(move |s| {
                            if active {
                                s
                            } else {
                                s.bg(alpha(0xFFFFFF, 0.08))
                            }
                        })
                        .on_press(move || {
                            state::set_playback_rate(rate);
                            close.set(false);
                            crate::logbook::event(
                                "player_rate",
                                serde_json::json!({"rate": rate, "how": "menu"}),
                            );
                        })
                        .child(
                            text(format_rate(rate))
                                .text_size(px(13.0))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if active { rgb(0xFFFFFF) } else { rgb(0xB4B4BC) })
                                .tabular_nums(),
                        )
                        .children(active.then(|| icon(Icon::Check, 14.0, || rgb(0x00D1D1))))
                        .into_element()
                }))
                .into_element();
        }
        view()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .children(PLAYBACK_RATES.iter().copied().map(move |rate| {
                let active = (rate - current).abs() < 0.001;
                view()
                    .h(px(28.0))
                    .px(px(9.0))
                    .rounded(px(6.0))
                    .bg(if active { demo_tint() } else { raised() })
                    .border_1()
                    .border_color(if active {
                        accent_border(0.45)
                    } else {
                        border()
                    })
                    .items_center()
                    .justify_center()
                    .focusable(true)
                    .focus_visible(keyboard_focus)
                    .role(AccessibilityRole::Button)
                    .label(format!("播放速度 {}", format_rate(rate)))
                    .hover(|s| s.bg(hover()))
                    .on_press(move || {
                        state::set_playback_rate(rate);
                        close.set(false);
                        crate::logbook::event(
                            "player_rate",
                            serde_json::json!({"rate": rate, "how": "menu"}),
                        );
                    })
                    .child(
                        text(format_rate(rate))
                            .text_size(px(10.5))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { accent() } else { muted() }),
                    )
                    .into_element()
            }))
            .into_element()
    })
    .into_element()
}

#[derive(Clone, Copy)]
struct MenuButtons {
    ignore: Signal<bool>,
    rate: ElementRef,
    quality: ElementRef,
    quality_menu: Signal<bool>,
}
fn menu_trigger(open: Signal<bool>, controls: MenuButtons, quality: bool) -> AnyElement {
    let reference = if quality {
        controls.quality
    } else {
        controls.rate
    };
    let label = if quality { "清晰度" } else { "倍速" };
    view()
        .h(px(30.))
        .px(px(8.))
        .rounded(px(5.))
        .items_center()
        .justify_center()
        .element_ref(&reference)
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(|s| s.bg(hover()))
        .style_when(
            move || open.get() && controls.quality_menu.get() == quality,
            |s| s.bg(accent_tint()),
        )
        .on_press(move || {
            let again = open.get_untracked() && controls.quality_menu.get_untracked() == quality;
            controls.ignore.set(true);
            controls.quality_menu.set(quality);
            open.set(!again);
        })
        .child(
            text(move || {
                if quality {
                    label.to_owned()
                } else {
                    let rate = stage_rate(normalize_rate(state::settings().get().playback_rate));
                    if (rate - 1.).abs() < 0.001 {
                        label.to_owned()
                    } else {
                        format_rate(rate)
                    }
                }
            })
            .text_size(px(12.5))
            .text_color(text_color()),
        )
        .into_element()
}

fn rate_button(open: Signal<bool>, (ignore, trigger): (Signal<bool>, ElementRef)) -> AnyElement {
    let settings = state::settings();
    let trial = crate::visual_preview::modern_shell();
    dynamic(move || {
        let current = stage_rate(normalize_rate(settings.get().playback_rate));
        if trial {
            let label_txt = if (current - 1.0).abs() < 0.001 {
                "倍速".to_owned()
            } else {
                format_rate(current)
            };
            return view()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(5.0))
                .bg(if open.get() {
                    hover()
                } else {
                    alpha(0x000000, 0.0)
                })
                .items_center()
                .justify_center()
                .element_ref(&trigger)
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label("倍速".to_owned())
                .hover(|s| s.bg(hover()))
                .on_press(move || {
                    ignore.set(true);
                    open.set(!open.get());
                })
                .child(
                    text(label_txt)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if open.get() { accent() } else { text_color() })
                        .tabular_nums(),
                )
                .into_element();
        }
        view()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .bg(if open.get() {
                raised()
            } else {
                alpha(0x000000, 0.0)
            })
            .border_1()
            .border_color(if open.get() {
                accent_border(0.35)
            } else {
                border()
            })
            .items_center()
            .justify_center()
            .element_ref(&trigger)
            .focusable(true)
            .focus_visible(keyboard_focus)
            .role(AccessibilityRole::Button)
            .label("倍速".to_owned())
            .hover(|s| s.bg(hover()))
            .on_press(move || {
                ignore.set(true);
                open.set(!open.get());
            })
            .child(
                text(format_rate(current))
                    .text_size(px(10.5))
                    .text_color(if open.get() { accent() } else { muted() })
                    .tabular_nums(),
            )
            .into_element()
    })
    .into_element()
}

fn rate_popover(
    open: Signal<bool>,
    quality_menu: Signal<bool>,
    context_at: Signal<Option<(f32, f32)>>,
    panel_open: Memo<bool>,
    fullscreen: Memo<bool>,
    portrait_mode: Memo<bool>,
) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    dynamic(move || {
        if !open.get() {
            return view().into_element();
        }
        if let Some((x, y)) = context_at.get() {
            let position = nsh_core::element::window();
            return view()
                .absolute()
                .left(px(x.clamp(0., (position.width.0 - 166.).max(0.))))
                .top(px(y.clamp(0., (position.height.0 - 205.).max(0.))))
                .w(px(160.))
                .p(px(6.))
                .gap(px(3.))
                .bg(preview_float())
                .rounded(px(8.))
                .border_1()
                .border_color(border())
                .z_index(70)
                .child(button(
                    if state::player().get_untracked().playing {
                        "暂停播放"
                    } else {
                        "恢复播放"
                    },
                    Btn::Ghost,
                    move || {
                        open.set(false);
                        state::cancel_auto_next();
                        state::toggle_play();
                    },
                ))
                .child(button("选集与片源", Btn::Ghost, move || {
                    open.set(false);
                    state::player().update(|p| {
                        p.panel_open = true;
                        p.panel_tab = PanelTab::Episodes;
                    });
                }))
                .child(button("播放倍速", Btn::Ghost, move || {
                    quality_menu.set(false);
                    context_at.set(None);
                }))
                .child(button("打开设置", Btn::Ghost, move || {
                    open.set(false);
                    super::shell::open_settings_modal();
                }))
                .into_element();
        }
        if trial {
            let right_offset = if panel_open.get() && !fullscreen.get() && !portrait_mode.get() {
                player_rail_width() + 56.0
            } else {
                56.0
            };
            let is_quality = quality_menu.get();
            let animate = crate::visual_preview::motion_enabled();
            let revealed = signal(!animate);
            if animate {
                set_timeout(std::time::Duration::from_millis(16), move || {
                    revealed.set(true)
                });
            }
            return view()
                .absolute()
                .right(px(right_offset))
                .bottom(px(62.0))
                .w(px(260.0))
                .p(px(10.0))
                .rounded(px(16.0))
                .bg(rgb(0x262626))
                .border_1()
                .border_color(alpha(0xFFFFFF, 0.08))
                .z_index(70)
                .pointer_events(PointerEvents::Auto)
                .opacity(move || if revealed.get() { 1.0_f32 } else { 0.0_f32 })
                .translate_y(move || px(if revealed.get() { 0.0 } else { 8.0 }))
                .transition_all()
                .duration(|| {
                    if crate::visual_preview::motion_enabled() {
                        150.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .ease_out()
                .flex_col()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(4.0))
                        .pb(px(4.0))
                        .border_b_1()
                        .border_b_color(alpha(0xFFFFFF, 0.08))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(
                                    view()
                                        .py(px(2.0))
                                        .focusable(true)
                                        .focus_visible(keyboard_focus)
                                        .role(AccessibilityRole::Tab)
                                        .label("倍速选择".to_owned())
                                        .accessibility_state(AccessibilityState {
                                            selected: !is_quality,
                                            ..Default::default()
                                        })
                                        .on_press(move |_: &PressEvent| quality_menu.set(false))
                                        .child(
                                            text("倍速选择")
                                                .text_size(px(13.0))
                                                .font_weight(if !is_quality {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if !is_quality {
                                                    rgb(0xFFFFFF)
                                                } else {
                                                    rgb(0x9A9AA2)
                                                }),
                                        ),
                                )
                                .child(
                                    view()
                                        .py(px(2.0))
                                        .focusable(true)
                                        .focus_visible(keyboard_focus)
                                        .role(AccessibilityRole::Tab)
                                        .label("画质选择".to_owned())
                                        .accessibility_state(AccessibilityState {
                                            selected: is_quality,
                                            ..Default::default()
                                        })
                                        .on_press(move |_: &PressEvent| quality_menu.set(true))
                                        .child(
                                            text("画质选择")
                                                .text_size(px(13.0))
                                                .font_weight(if is_quality {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_quality {
                                                    rgb(0xFFFFFF)
                                                } else {
                                                    rgb(0x9A9AA2)
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .size(px(22.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_center()
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Button)
                                .label(if is_quality {
                                    "关闭清晰度菜单"
                                } else {
                                    "关闭倍速菜单"
                                })
                                .hover(|s| s.bg(alpha(0xFFFFFF, 0.1)))
                                .on_press(move |_: &PressEvent| open.set(false))
                                .child(icon(Icon::Close, 12.0, || rgb(0x9A9AA2))),
                        ),
                )
                .child(if is_quality {
                    super::pages::quality_controls::menu(Some(open))
                } else {
                    rate_options(open)
                })
                .into_element();
        }
        view()
            .absolute()
            .right(px(16.0))
            .bottom(px(100.0))
            .p(px(8.0))
            .rounded(px(10.0))
            .bg(preview_float())
            .border_1()
            .border_color(accent_border(0.32))
            .z_index(70)
            .pointer_events(PointerEvents::Auto)
            .flex_col()
            .gap(px(5.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        text("播放速度".to_owned())
                            .flex_1()
                            .text_size(px(10.0))
                            .text_color(faint()),
                    )
                    .child(
                        view()
                            .size(px(20.0))
                            .rounded(px(4.0))
                            .items_center()
                            .justify_center()
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label("关闭倍速菜单".to_owned())
                            .hover(|s| s.bg(hover()))
                            .on_press(move |_: &PressEvent| open.set(false))
                            .child(icon(Icon::Close, 11.0, muted)),
                    ),
            )
            .child(rate_options(open))
            .into_element()
    })
    .into_element()
}

fn stage_ctrl_icon(name: Icon, label: &'static str, on_press: impl Fn() + 'static) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    view()
        .size(px(30.0))
        .rounded(px(6.0))
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(move |s| {
            s.bg(if trial {
                alpha(0xffffff, 0.14)
            } else {
                hover()
            })
        })
        .on_press(on_press)
        .child(icon(name, 17.0, move || {
            if trial {
                rgb(0xF2F2F5).into()
            } else {
                text_color()
            }
        }))
        .into_element()
}

fn stage_txt_btn(
    label: &'static str,
    active: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    view()
        .h(px(28.0))
        .px(px(8.0))
        .rounded(px(5.0))
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(move |s| {
            s.bg(if trial {
                alpha(0xffffff, 0.14)
            } else {
                hover()
            })
        })
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        accent()
                    } else if trial {
                        rgb(0xF2F2F5).into()
                    } else {
                        text_color()
                    }
                }),
        )
        .into_element()
}

fn preview_frame(hover: Signal<Option<f32>>) -> Signal<Option<nsh_core::element::ImageSrc>> {
    use crate::media_read::{self, Cancel};
    let image = signal(None);
    let request = computed(move || {
        let ratio = hover.get()?;
        if state::settings().get().disable_thumbnail {
            return None;
        }
        let p = state::player().get();
        if p.phase != PlayPhase::Ready || p.duration <= 0. {
            return None;
        }
        Some((p.load_token, (p.duration * ratio as f64).floor() as u64))
    });
    let active = stored(Rc::new(std::cell::RefCell::new(Cancel::default())));
    let stop = move || {
        active
            .get()
            .borrow()
            .store(true, std::sync::atomic::Ordering::Relaxed)
    };
    cleanup({
        let current = active.get();
        move || {
            current
                .borrow()
                .store(true, std::sync::atomic::Ordering::Relaxed)
        }
    });
    effect(move || {
        let key = request.get();
        stop();
        image.set(None);
        let Some((_, at)) = key else { return };
        let cancel = Cancel::default();
        *active.get().borrow_mut() = cancel.clone();
        let url = state::player().get_untracked().url();
        spawn(async move {
            tokio::time::sleep(Duration::from_millis(220)).await;
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let result = media_read::background(cancel, move |c| {
                media_read::frame(&url, at as f64, true, c)
            })
            .await;
            if let Ok(bytes) = result
                && request.get_untracked() == key
            {
                image.set(Some(nsh_core::element::ImageSrc::rgba(
                    192,
                    108,
                    std::sync::Arc::<[u8]>::from(bytes),
                )));
            }
        });
    });
    image
}

fn frame_export() -> AnyElement {
    let busy = signal(false);
    crate::ui::widgets::button_enabled(
        "保存当前视频帧",
        Btn::Secondary,
        move || busy.get() || state::player().get().phase != PlayPhase::Ready,
        move || {
            if busy.get_untracked() {
                return;
            }
            let p = state::player().get_untracked();
            let at = p.position;
            let url = p.url();
            let token = p.load_token;
            let dialog = nsh_core::element::pick_save_path(
                nsh_core::file_dialog::SaveDialog::new()
                    .title("保存当前视频帧")
                    .file_name(format!("MoonTVPlus-{}ms.png", (at * 1000.) as u64))
                    .filter(FileFilter::new("PNG", ["png"])),
            );
            busy.set(true);
            spawn(async move {
                let result = async {
                    let Some(dest) = dialog.await.map_err(|_| "无法选择保存位置")? else {
                        return Ok(false);
                    };
                    if state::player().get_untracked().load_token != token {
                        return Err("媒体已经切换");
                    }
                    let bytes = crate::media_read::background(Default::default(), move |c| {
                        crate::media_read::frame(&url, at, false, c)
                    })
                    .await?;
                    if state::player().get_untracked().load_token != token {
                        return Err("媒体已经切换");
                    }
                    if dest
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_none_or(|e| !e.eq_ignore_ascii_case("png"))
                    {
                        return Err("请选择 PNG 文件名");
                    }
                    crate::media_read::background(Default::default(), move |_| {
                        crate::media_read::save_png(&dest, &bytes)
                    })
                    .await?;
                    Ok(true)
                }
                .await;
                busy.set(false);
                match result {
                    Ok(true) => state::toast("已保存原片视频帧", state::ToastTone::Success),
                    Ok(false) => (),
                    Err(e) => state::toast(e, state::ToastTone::Error),
                }
            });
        },
    )
}

fn control_bar(
    video: ElementRef,
    track_width: Signal<f32>,
    seek_hover: Signal<Option<f32>>,
    seek_dragging: Signal<bool>,
    rate_open: Signal<bool>,
    rate_controls: MenuButtons,
    compact: bool,
) -> AnyElement {
    let player = state::player();
    let preview = preview_frame(seek_hover);
    let playing = computed(move || player.get().playing);
    let position = computed(move || player.get().position);
    let duration = computed(move || player.get().duration);
    let shown_progress = computed(move || {
        if seek_dragging.get() {
            seek_hover.get().unwrap_or_else(|| player.get().progress())
        } else {
            player.get().progress()
        }
    });
    let is_muted = computed(move || player.get().muted);
    if crate::visual_preview::modern_shell() && !compact {
        let panel_open = computed(move || player.get().panel_open);
        let panel_tab = computed(move || player.get().panel_tab);
        return view()
            .w_full()
            .pt(px(14.0))
            .pb(px(9.0))
            .px(px(16.0))
            .bg_linear_to_b()
            .gradient_from(alpha(0x000000, 0.0))
            .gradient_to(alpha(0x000000, 0.88))
            .flex_col()
            .gap(px(5.0))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(move || format_time(position.get()))
                            .text_size(px(11.5))
                            .text_color(rgb(0xEAEAEF))
                            .tabular_nums(),
                    )
                    .child(
                        text(move || format_time(duration.get()))
                            .text_size(px(11.5))
                            .text_color(rgb(0xEAEAEF))
                            .tabular_nums(),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .h(px(24.0))
                    .relative()
                    .items_center()
                    .justify_center()
                    .on_layout(move |bounds: &Bounds<Points>| track_width.set(bounds.size.width.0))
                    .on_mouse_move(move |event: &MouseEvent| {
                        let width = track_width.get().max(1.0);
                        let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                        let dragging = event.pressed_button.is_some() && seek_dragging.get();
                        seek_hover.set(Some(ratio));
                        seek_dragging.set(dragging);
                    })
                    .on_mouse_leave(move |_: &MouseEvent| {
                        seek_hover.set(None);
                        seek_dragging.set(false);
                    })
                    .on_press_down(move |event: &PressEvent| {
                        let width = track_width.get().max(1.0);
                        let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                        seek_hover.set(Some(ratio));
                        seek_dragging.set(true);
                    })
                    .on_mouse_up(move |event: &MouseEvent| {
                        let current = state::player().get();
                        if !seek_dragging.get() {
                            return;
                        }
                        let width = track_width.get().max(1.0);
                        let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                        let target = current.duration * ratio as f64;
                        video.seek(target);
                        state::set_position_after_seek(target);
                        seek_hover.set(Some(ratio));
                        seek_dragging.set(false);
                        crate::logbook::event(
                            "player_seek",
                            serde_json::json!({"to": target, "ratio": ratio, "drag": true}),
                        );
                    })
                    .child(
                        view()
                            .w_full()
                            .h(move || {
                                px(if seek_hover.get().is_some() || seek_dragging.get() {
                                    6.0
                                } else {
                                    3.5
                                })
                            })
                            .rounded_full()
                            .bg(alpha(0xFFFFFF, 0.25))
                            .overflow_hidden()
                            .child(
                                view()
                                    .h_full()
                                    .w(move || percentage(shown_progress.get()))
                                    .rounded_full()
                                    .bg(accent()),
                            ),
                    )
                    .child(dynamic(move || {
                        let style = super::site_art::current();
                        if style.thumb != "custom" && style.thumb != "preset" {
                            return view()
                                .absolute()
                                .left(move || {
                                    px((shown_progress.get() * track_width.get() - 6.0)
                                        .clamp(0.0, (track_width.get() - 12.0).max(0.0)))
                                })
                                .size(px(12.0))
                                .rounded_full()
                                .bg(rgb(0xFFFFFF))
                                .scale(move || {
                                    if seek_hover.get().is_some() || seek_dragging.get() {
                                        1.15_f32
                                    } else {
                                        0.85_f32
                                    }
                                })
                                .transition_transform()
                                .duration(|| {
                                    if crate::visual_preview::motion_enabled() {
                                        120.0_f32
                                    } else {
                                        0.0_f32
                                    }
                                })
                                .ease_out()
                                .pointer_events(PointerEvents::None)
                                .into_element();
                        }
                        let marker = if style.thumb == "custom" && !style.custom.is_empty() {
                            image(style.custom)
                                .size(px(16.))
                                .object_fit(ResizeMode::Contain)
                                .into_element()
                        } else {
                            icon(
                                if style.preset.contains("sun") {
                                    Icon::Sun
                                } else {
                                    Icon::Moon
                                },
                                14.,
                                accent,
                            )
                        };
                        view()
                            .absolute()
                            .left(move || {
                                px((shown_progress.get() * track_width.get() - 8.)
                                    .clamp(0., (track_width.get() - 16.).max(0.)))
                            })
                            .pointer_events(PointerEvents::None)
                            .child(marker)
                            .into_element()
                    }))
                    .child(dynamic(move || {
                        let Some(ratio) = seek_hover.get() else {
                            return view().into_element();
                        };
                        let duration = player.get().duration;
                        let width = track_width.get().max(1.0);
                        let frame = preview.get();
                        let bubble_width = if frame.is_some() { 144.0_f32 } else { 64.0 };
                        let left = (ratio * width - bubble_width / 2.0)
                            .clamp(0.0, (width - bubble_width).max(0.0));
                        let target = duration * ratio as f64;
                        view()
                            .absolute()
                            .left(px(left))
                            .bottom(px(16.0))
                            .w(px(bubble_width))
                            .h(px(if frame.is_some() { 103.0 } else { 22.0 }))
                            .rounded(px(5.0))
                            .bg(preview_float())
                            .border_1()
                            .border_color(hover())
                            .items_center()
                            .justify_center()
                            .pointer_events(PointerEvents::None)
                            .children(
                                frame.map(|src| image(src).w(px(144.)).h(px(81.)).into_element()),
                            )
                            .child(
                                text(format_time(target))
                                    .text_size(px(10.5))
                                    .text_color(text_color())
                                    .tabular_nums()
                                    .number_of_lines(1),
                            )
                            .into_element()
                    })),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                view()
                                    .size(px(34.0))
                                    .rounded_full()
                                    .items_center()
                                    .justify_center()
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label("播放 / 暂停".to_owned())
                                    .hover(|s| s.bg(alpha(0xFFFFFF, 0.14)))
                                    .on_press(move || {
                                        state::cancel_auto_next();
                                        state::toggle_play();
                                    })
                                    .child(dynamic(move || {
                                        icon(
                                            if playing.get() {
                                                Icon::Pause
                                            } else {
                                                Icon::Play
                                            },
                                            19.0,
                                            || rgb(0xFFFFFF),
                                        )
                                    })),
                            )
                            .child(stage_ctrl_icon(Icon::SkipForward, "下一集", move || {
                                state::cancel_auto_next();
                                state::next_episode(false);
                            }))
                            .child(dynamic(move || {
                                stage_ctrl_icon(
                                    if is_muted.get() {
                                        Icon::Mute
                                    } else {
                                        Icon::Volume
                                    },
                                    "音量",
                                    move || {
                                        let mut state = player.get();
                                        state.muted = !state.muted;
                                        player.set(state);
                                    },
                                )
                            }))
                            .child(stage_txt_btn(
                                "弹幕",
                                move || panel_open.get() && panel_tab.get() == PanelTab::Comments,
                                move || {
                                    let mut state = player.get();
                                    if state.panel_open && state.panel_tab == PanelTab::Comments {
                                        state.panel_open = false;
                                    } else {
                                        state.panel_open = true;
                                        state.panel_tab = PanelTab::Comments;
                                    }
                                    player.set(state);
                                },
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(favorite_button())
                            .child(menu_trigger(rate_open, rate_controls, false))
                            .child(menu_trigger(rate_open, rate_controls, true))
                            .child(stage_txt_btn(
                                "换源",
                                move || panel_open.get() && panel_tab.get() == PanelTab::Sources,
                                move || {
                                    let mut state = player.get();
                                    if state.panel_open && state.panel_tab == PanelTab::Sources {
                                        state.panel_open = false;
                                    } else {
                                        state.panel_open = true;
                                        state.panel_tab = PanelTab::Sources;
                                    }
                                    player.set(state);
                                },
                            ))
                            .child(stage_txt_btn(
                                "字幕",
                                move || panel_open.get() && panel_tab.get() == PanelTab::Subtitles,
                                move || {
                                    let mut state = player.get();
                                    if state.panel_open && state.panel_tab == PanelTab::Subtitles {
                                        state.panel_open = false;
                                    } else {
                                        state.panel_open = true;
                                        state.panel_tab = PanelTab::Subtitles;
                                    }
                                    player.set(state);
                                },
                            ))
                            .child(stage_txt_btn(
                                "选集",
                                move || panel_open.get() && panel_tab.get() == PanelTab::Episodes,
                                move || {
                                    let mut state = player.get();
                                    if state.panel_open && state.panel_tab == PanelTab::Episodes {
                                        state.panel_open = false;
                                    } else {
                                        state.panel_open = true;
                                        state.panel_tab = PanelTab::Episodes;
                                    }
                                    player.set(state);
                                },
                            ))
                            .child(stage_ctrl_icon(Icon::Fullscreen, "全屏", {
                                let window = current_window();
                                move || {
                                    let full = state::player().get().fullscreen;
                                    state::player_fullscreen_exiting()
                                        .set(PlayerFullscreenExiting(full));
                                    window.set_mode(if full {
                                        WindowMode::Normal
                                    } else {
                                        WindowMode::FullScreen
                                    });
                                    let mut state = state::player().get();
                                    state.fullscreen = !full;
                                    state::player().set(state);
                                    crate::logbook::event(
                                        "player_fullscreen",
                                        serde_json::json!({"full": !full, "how": "button"}),
                                    );
                                }
                            })),
                    ),
            )
            .into_element();
    }
    let time_width = if compact { 46.0 } else { 54.0 };
    view()
        .h(px(if compact { 76.0 } else { 88.0 }))
        .px(px(if compact { 10.0 } else { 16.0 }))
        .bg(surface())
        .border_t_1()
        .border_t_color(line())
        .flex_row()
        .items_center()
        .gap(px(if compact { 5.0 } else { 8.0 }))
        .child(
            view()
                .size(px(if compact { 34.0 } else { 38.0 }))
                .rounded_full()
                .bg(action())
                .items_center()
                .justify_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label("播放 / 暂停".to_owned())
                .on_press(move || {
                    state::cancel_auto_next();
                    state::toggle_play();
                })
                .child(dynamic(move || {
                    icon(
                        if playing.get() {
                            Icon::Pause
                        } else {
                            Icon::Play
                        },
                        if compact { 15.0 } else { 17.0 },
                        on_accent,
                    )
                })),
        )
        .child(control_icon(Icon::SkipForward, "下一集", move || {
            state::cancel_auto_next();
            state::next_episode(false);
        }))
        .child(
            view()
                .flex_1()
                .min_w(px(if compact { 80.0 } else { 160.0 }))
                .h_full()
                .flex_row()
                .items_center()
                .gap(px(if compact { 5.0 } else { 8.0 }))
                .child(
                    text(move || format_time(position.get()))
                        .w(px(time_width))
                        .flex_shrink_0()
                        .text_size(px(if compact { 9.5 } else { 10.5 }))
                        .text_color(muted())
                        .tabular_nums()
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .relative()
                        .items_center()
                        .justify_center()
                        .on_layout(move |bounds: &Bounds<Points>| {
                            track_width.set(bounds.size.width.0)
                        })
                        .on_mouse_move(move |event: &MouseEvent| {
                            let width = track_width.get().max(1.0);
                            let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                            let dragging = event.pressed_button.is_some() && seek_dragging.get();
                            seek_hover.set(Some(ratio));
                            seek_dragging.set(dragging);
                        })
                        .on_mouse_leave(move |_: &MouseEvent| {
                            seek_hover.set(None);
                            seek_dragging.set(false);
                        })
                        .on_press_down(move |event: &PressEvent| {
                            let width = track_width.get().max(1.0);
                            let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                            seek_hover.set(Some(ratio));
                            seek_dragging.set(true);
                        })
                        .on_mouse_up(move |event: &MouseEvent| {
                            let current = state::player().get();
                            if !seek_dragging.get() {
                                return;
                            }
                            let width = track_width.get().max(1.0);
                            let ratio = (event.position.x.0 / width).clamp(0.0, 1.0);
                            let target = current.duration * ratio as f64;
                            video.seek(target);
                            state::set_position_after_seek(target);
                            seek_hover.set(Some(ratio));
                            seek_dragging.set(false);
                            crate::logbook::event(
                                "player_seek",
                                serde_json::json!({"to": target, "ratio": ratio, "drag": true}),
                            );
                        })
                        .child(
                            view()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(border())
                                .overflow_hidden()
                                .child(
                                    view()
                                        .h_full()
                                        .w(move || percentage(shown_progress.get()))
                                        .rounded_full()
                                        .bg(accent()),
                                ),
                        )
                        .child(dynamic(move || {
                            let Some(ratio) = seek_hover.get() else {
                                return view().into_element();
                            };
                            let duration = player.get().duration;
                            let width = track_width.get().max(1.0);
                            let frame = preview.get();
                            let bubble_width = if frame.is_some() { 144.0_f32 } else { 64.0 };
                            let left = (ratio * width - bubble_width / 2.0)
                                .clamp(0.0, (width - bubble_width).max(0.0));
                            let target = duration * ratio as f64;
                            view()
                                .absolute()
                                .left(px(left))
                                .bottom(px(18.0))
                                .w(px(bubble_width))
                                .h(px(if frame.is_some() { 103.0 } else { 22.0 }))
                                .rounded(px(5.0))
                                .bg(raised())
                                .border_1()
                                .border_color(border())
                                .items_center()
                                .justify_center()
                                .pointer_events(PointerEvents::None)
                                .children(
                                    frame.map(|src| {
                                        image(src).w(px(144.)).h(px(81.)).into_element()
                                    }),
                                )
                                .child(
                                    text(format_time(target))
                                        .text_size(px(10.0))
                                        .text_color(text_color())
                                        .tabular_nums()
                                        .number_of_lines(1),
                                )
                                .into_element()
                        })),
                )
                .child(
                    view().w(px(time_width)).flex_shrink_0().items_end().child(
                        text(move || format_time(duration.get()))
                            .text_size(px(if compact { 9.5 } else { 10.5 }))
                            .text_color(muted())
                            .tabular_nums()
                            .number_of_lines(1),
                    ),
                ),
        )
        .child(dynamic(move || {
            control_icon(
                if is_muted.get() {
                    Icon::Mute
                } else {
                    Icon::Volume
                },
                "音量",
                move || {
                    let mut state = player.get();
                    state.muted = !state.muted;
                    player.set(state);
                },
            )
        }))
        .child(favorite_button())
        .child(rate_button(
            rate_open,
            (rate_controls.ignore, rate_controls.rate),
        ))
        .child(control_icon(Icon::Panel, "选集", move || {
            let mut state = player.get();
            state.panel_open = !state.panel_open;
            state.panel_tab = PanelTab::Episodes;
            player.set(state);
        }))
        .children((!compact).then(|| {
            control_icon(Icon::Server, "换源", move || {
                let mut state = player.get();
                state.panel_open = true;
                state.panel_tab = PanelTab::Sources;
                player.set(state);
            })
        }))
        .child(control_icon(Icon::Fullscreen, "全屏", {
            let window = current_window();
            move || {
                let full = state::player().get().fullscreen;
                state::player_fullscreen_exiting().set(PlayerFullscreenExiting(full));
                window.set_mode(if full {
                    WindowMode::Normal
                } else {
                    WindowMode::FullScreen
                });
                let mut state = state::player().get();
                state.fullscreen = !full;
                state::player().set(state);
                crate::logbook::event(
                    "player_fullscreen",
                    serde_json::json!({"full": !full, "how": "button"}),
                );
            }
        }))
        .into_element()
}

#[derive(Clone, Copy)]
struct LocalSubtitles {
    lifecycle: Owner,
    track: Signal<Option<(u64, Rc<Track>)>>,
    enabled: Signal<bool>,
    size: Signal<f32>,
    picking: Signal<bool>,
    selection: Signal<u64>,
    video_size: Signal<(u32, u32)>,
    fit: Signal<ResizeMode>,
    mirror: Signal<bool>,
}

impl LocalSubtitles {
    fn new() -> Self {
        let subtitles = Self {
            lifecycle: Owner::current(),
            track: signal(None),
            enabled: signal(true),
            size: signal(24.0),
            picking: signal(false),
            selection: signal(0),
            video_size: signal((1280, 720)),
            fit: signal(ResizeMode::Contain),
            mirror: signal(false),
        };
        let load = computed(|| state::player().get().load_token);
        effect(move || {
            let token = load.get();
            if subtitles
                .track
                .get_untracked()
                .is_some_and(|(loaded, _)| loaded != token)
            {
                let p = state::player().get_untracked();
                if p.quality
                    .as_ref()
                    .is_some_and(|(generation, _, _)| *generation == token)
                {
                    subtitles.track.update(|track| {
                        if let Some((generation, _)) = track {
                            *generation = token;
                        }
                    });
                } else {
                    subtitles.track.set(None);
                }
            }
        });
        subtitles
    }

    fn choose(self) {
        if self.picking.get_untracked() {
            return;
        }
        let token = state::player().get_untracked().load_token;
        self.selection.update(|v| *v = v.wrapping_add(1));
        self.picking.set(true);
        let dialog =
            nsh_core::element::pick_paths(OpenDialog::files().title("选择本地字幕").filter(
                FileFilter::new(
                    "字幕 · SRT / VTT / ASS / SSA / PGS",
                    ["srt", "vtt", "sup", "pgs", "ass", "ssa"],
                ),
            ));
        self.lifecycle.run(|| {
            spawn(async move {
                let picked = dialog.await;
                let result = match picked {
                    Ok(Some(paths)) => {
                        let Some(path) = paths.into_iter().next() else {
                            self.picking.set(false);
                            return;
                        };
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        let worker = std::thread::Builder::new().spawn(move || {
                            let _ = tx.send(Track::load(&path));
                        });
                        if worker.is_ok() {
                            rx.await.unwrap_or(Err("字幕读取任务未完成"))
                        } else {
                            Err("无法启动字幕读取任务")
                        }
                    }
                    Ok(None) => {
                        self.picking.set(false);
                        return;
                    }
                    Err(_) => Err("无法打开字幕文件选择窗口"),
                };
                self.picking.set(false);
                if state::route() != state::Route::Player
                    || state::player().get_untracked().load_token != token
                {
                    return;
                }
                match result {
                    Ok(track) => {
                        self.enabled.set(true);
                        self.track.set(Some((token, Rc::new(track))));
                        state::toast("已加载本地字幕", state::ToastTone::Success);
                    }
                    Err(message) => state::toast(message, state::ToastTone::Error),
                }
            })
        });
    }

    fn choose_source(self, source: crate::model::SubtitleSource) {
        if self.picking.get_untracked() {
            return;
        }
        let token = state::player().get_untracked().load_token;
        let url = crate::relay::url(&source.url).unwrap_or_else(|| source.url.clone());
        self.selection.update(|v| *v = v.wrapping_add(1));
        self.picking.set(true);
        self.lifecycle.run(|| {
            spawn(async move {
                let (tx, rx) = tokio::sync::oneshot::channel();
                let worker = std::thread::Builder::new().spawn(move || {
                    let _ = tx.send(Track::from_source(&source, &url));
                });
                let result = if worker.is_ok() {
                    rx.await.unwrap_or(Err("字幕读取任务未完成"))
                } else {
                    Err("无法启动字幕读取任务")
                };
                self.picking.set(false);
                if state::route() != state::Route::Player
                    || state::player().get_untracked().load_token != token
                {
                    return;
                }
                match result {
                    Ok(track) => {
                        self.track.set(Some((token, Rc::new(track))));
                        self.enabled.set(true);
                        state::toast("已加载来源字幕", state::ToastTone::Success);
                    }
                    Err(e) => state::toast(e, state::ToastTone::Error),
                }
            })
        });
    }

    fn picture_controls(self) -> AnyElement {
        view()
            .gap(px(6.))
            .child(text("画面").text_color(text_color()))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(
                        [
                            (ResizeMode::Contain, "原片比例"),
                            (ResizeMode::Cover, "裁切填满"),
                            (ResizeMode::Stretch, "拉伸填满"),
                        ]
                        .into_iter()
                        .map(|(m, label)| {
                            button(
                                label,
                                if self.fit.get() == m {
                                    Btn::Primary
                                } else {
                                    Btn::Secondary
                                },
                                move || self.fit.set(m),
                            )
                        }),
                    )
                    .child(button(
                        "水平翻转",
                        if self.mirror.get() {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || self.mirror.set(!self.mirror.get_untracked()),
                    ))
                    .into_element()
            }))
            .child(frame_export())
            .into_element()
    }

    fn embedded_controls(self) -> AnyElement {
        use crate::media_read::{self, Cancel, EmbeddedTrack};
        let rows = signal(Vec::<EmbeddedTrack>::new());
        let status = signal(String::new());
        let busy = signal(false);
        let active = stored(std::rc::Rc::new(std::cell::RefCell::new(Cancel::default())));
        let stop = move || {
            active
                .get()
                .borrow()
                .store(true, std::sync::atomic::Ordering::Relaxed)
        };
        cleanup({
            let current = active.get();
            move || {
                current
                    .borrow()
                    .store(true, std::sync::atomic::Ordering::Relaxed)
            }
        });
        let generation = computed(|| state::player().get().load_token);
        effect(move || {
            let _ = generation.get();
            stop();
            rows.set(vec![]);
            status.set(String::new());
            busy.set(false);
        });
        let run = move |choice: Option<EmbeddedTrack>| {
            if busy.get_untracked() || self.picking.get_untracked() {
                return;
            }
            let player = state::player().get_untracked();
            let token = player.load_token;
            let selection = self.selection.get_untracked();
            let url = player.url();
            let cancel = Cancel::default();
            *active.get().borrow_mut() = cancel.clone();
            busy.set(true);
            status.set("正在读取当前媒体…".into());
            spawn(async move {
                let result = media_read::background(cancel, move |c| {
                    if let Some(track) = choice {
                        media_read::subtitle(&url, &track, c).map(|s| (None, Some(s)))
                    } else {
                        media_read::tracks(&url, c).map(|r| (Some(r), None))
                    }
                })
                .await;
                if state::player().get_untracked().load_token != token {
                    return;
                }
                busy.set(false);
                match result {
                    Ok((Some(r), _)) => {
                        status.set(if r.is_empty() {
                            "此媒体没有内嵌字幕".into()
                        } else {
                            format!("共 {} 条字幕轨", r.len())
                        });
                        rows.set(r);
                    }
                    Ok((_, Some(track))) if selection == self.selection.get_untracked() => {
                        self.track.set(Some((token, Rc::new(track))));
                        self.enabled.set(true);
                        status.set("已载入内嵌字幕".into());
                    }
                    Ok(_) => (),
                    Err(e) => status.set(e.into()),
                }
            });
        };
        view()
            .gap(px(5.))
            .child(crate::ui::widgets::button_enabled(
                "读取内嵌字幕",
                Btn::Secondary,
                move || busy.get() || self.picking.get(),
                move || run(None),
            ))
            .child(text(move || status.get()).text_color(muted()))
            .child(dynamic(move || {
                view()
                    .gap(px(4.))
                    .children(rows.get().into_iter().map(|track| {
                        let supported = track.supported();
                        let label = if supported {
                            track.label()
                        } else {
                            format!("{} · 不支持此编码", track.label())
                        };
                        crate::ui::widgets::button_enabled(
                            label,
                            Btn::Secondary,
                            move || busy.get() || !supported,
                            move || run(Some(track.clone())),
                        )
                    }))
                    .into_element()
            }))
            .into_element()
    }

    fn controls(self) -> AnyElement {
        let available = computed(|| {
            state::player()
                .get()
                .current()
                .map(|item| item.subtitles.clone())
                .unwrap_or_default()
        });
        view()
            .flex_col()
            .gap(px(12.0))
            .child(dynamic(move || {
                let tracks = available.get();
                view()
                    .gap(px(6.0))
                    .children(tracks.into_iter().map(|track| {
                        crate::ui::widgets::button_enabled(
                            format!("来源 · {}", track.label),
                            Btn::Secondary,
                            move || self.picking.get(),
                            move || self.choose_source(track.clone()),
                        )
                    }))
                    .into_element()
            }))
            .child(self.embedded_controls())
            .child(button(
                "选择本地字幕文件",
                Btn::Primary,
                move || self.choose(),
            ))
            .child(dynamic(move || {
                let Some((_, track)) = self.track.get() else {
                    return text(if self.picking.get() {
                        "正在读取字幕…"
                    } else {
                        "尚未加载字幕"
                    })
                    .text_color(muted())
                    .into_element();
                };
                let enabled = self.enabled.get();
                view()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        text(track.name.clone())
                            .text_color(text_color())
                            .number_of_lines(1),
                    )
                    .child(button(
                        if enabled {
                            "关闭字幕"
                        } else {
                            "显示字幕"
                        },
                        Btn::Secondary,
                        move || self.enabled.set(!enabled),
                    ))
                    .children((track.bitmap.is_none() && track.styled.is_none()).then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(button("缩小", Btn::Secondary, move || {
                                self.size.set((self.size.get() - 4.0).max(16.0))
                            }))
                            .child(
                                text(move || format!("{:.0} pt", self.size.get()))
                                    .text_color(muted()),
                            )
                            .child(button("放大", Btn::Secondary, move || {
                                self.size.set((self.size.get() + 4.0).min(48.0))
                            }))
                    }))
                    .into_element()
            }))
            .into_element()
    }
}

fn styled_overlay(subtitles: LocalSubtitles) -> AnyElement {
    let image_src = signal(None::<nsh_core::element::ImageSrc>);
    let last = signal((0usize, 0u64));
    let clock = signal((0u64, 0.0f64, 0u64));
    set_interval(Duration::from_millis(42), move || {
        let track = subtitles.track.get_untracked();
        let styled = track.as_ref().and_then(|(_, t)| t.styled.as_ref());
        let Some(worker) = styled.filter(|_| subtitles.enabled.get_untracked()) else {
            if last.get_untracked() != (0, 0) {
                last.set((0, 0));
                image_src.set(None);
            }
            return;
        };
        let p = state::player().get_untracked();
        let (token, track) = track.as_ref().unwrap();
        if *token != p.load_token || p.phase != PlayPhase::Ready {
            if last.get_untracked() != (0, 0) {
                image_src.set(None);
                last.set((0, 0));
            }
            return;
        }
        let now = crate::api_transport::now_ms();
        let (generation, prev, since) = clock.get_untracked();
        let at = if generation != *token || prev != p.position || !p.playing || p.buffering {
            clock.set((*token, p.position, now));
            p.position
        } else {
            p.position
                + now.saturating_sub(since).min(350) as f64
                    * 0.001
                    * f64::from(stage_rate(state::settings().get_untracked().playback_rate))
        };
        let (w, h) = subtitles.video_size.get_untracked();
        let scale = (1280.0 / w.max(h) as f64).min(1.0);
        let f = worker.frame(
            at,
            (w as f64 * scale).round() as u32,
            (h as f64 * scale).round() as u32,
        );
        let key = (Rc::as_ptr(track) as usize, f.serial);
        if last.get_untracked() != key {
            last.set(key);
            image_src.set(
                f.pixels
                    .map(|p| nsh_core::element::ImageSrc::rgba(f.width, f.height, p)),
            );
        }
    });
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || match image_src.get() {
            Some(src) => image(src)
                .w_full()
                .h_full()
                .object_fit(ResizeMode::Contain)
                .into_element(),
            None => view().into_element(),
        }))
        .into_element()
}
fn bitmap_overlay(subtitles: LocalSubtitles) -> AnyElement {
    let frame = computed(move || {
        let p = state::player().get();
        if !subtitles.enabled.get() || p.phase != PlayPhase::Ready {
            return None;
        }
        let (token, track) = subtitles.track.get()?;
        if token != p.load_token {
            return None;
        }
        let index = track.bitmap.as_ref()?.index(p.position)?;
        Some((Rc::as_ptr(&track) as usize, index))
    });
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            let Some((_, i)) = frame.get() else {
                return view().into_element();
            };
            let Some((_, track)) = subtitles.track.get_untracked() else {
                return view().into_element();
            };
            let Some(Ok((w, h, pixels))) = track.bitmap.as_ref().map(|t| t.render(i)) else {
                return text("PGS 位图无效")
                    .text_color(rgb(0xffffff))
                    .into_element();
            };
            image(nsh_core::element::ImageSrc::rgba(w, h, pixels))
                .w_full()
                .h_full()
                .object_fit(ResizeMode::Contain)
                .into_element()
        }))
        .into_element()
}
fn subtitle_overlay(subtitles: LocalSubtitles, portrait: bool) -> AnyElement {
    let player = state::player();
    let bottom = state::player_bottom_chrome();
    let caption = computed(move || {
        let current = player.get();
        if !subtitles.enabled.get() || current.phase != PlayPhase::Ready {
            return String::new();
        }
        subtitles
            .track
            .get()
            .filter(|(token, _)| *token == current.load_token)
            .map_or_else(String::new, |(_, track)| track.at(current.position))
    });
    view()
        .absolute()
        .left(px(16.0))
        .right(px(16.0))
        .bottom(move || {
            px(if !portrait && bottom.get().0 {
                104.0
            } else {
                28.0
            })
        })
        .flex_col()
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            let value = caption.get();
            if value.is_empty() {
                return view().into_element();
            }
            view()
                .max_w(nsh_core::geometry::relative(1.0))
                .px(px(12.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(alpha(0x000000, 0.82))
                .pointer_events(PointerEvents::None)
                .child(
                    text(value)
                        .text_size(move || px(subtitles.size.get()))
                        .text_color(rgb(0xffffff))
                        .text_center()
                        .number_of_lines(4),
                )
                .into_element()
        }))
        .into_element()
}

fn panel(
    open: Memo<bool>,
    player: Signal<state::PlayerState>,
    subtitles: LocalSubtitles,
    comments: super::comments::Comments,
    names: super::episode_names::Labels,
) -> AnyElement {
    let room_joined = computed(super::pages::room_page::joined);
    let phase = computed(move || player.get().phase);
    let queue = computed(move || {
        let state = player.get();
        (state.load_token, state.index, state.queue.clone())
    });
    let work = computed(move || player.get().work.clone());
    let tab = computed(move || player.get().panel_tab);
    let trial = crate::visual_preview::modern_shell();
    dynamic(move || {
        let (_, current, items) = queue.get();
        let rules = state::settings().get().episode_filter;
        let show = rules.matcher();
        let work = work.get();
        let tab = tab.get();
        let chat_enabled = state::session().get_untracked().chat.player;
        let ask = move || player.update(|p| p.panel_tab = PanelTab::Chat);
        let chat = move || {
            let p = player.get_untracked();
            let topic = p.trace.as_ref().map(|t| {
                (
                    t.title.clone(),
                    t.year.clone(),
                    p.current().map(|q| q.index).unwrap_or(0),
                )
            });
            super::pages::chat_page::content(topic, None)
        };
        if trial {
            let width = player_rail_width();
            let more_tools = signal(false);
            let trace = player.get_untracked().trace;
            let show_title = trace
                .as_ref()
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "当前播放".to_owned());
            let src_name = trace
                .as_ref()
                .map(|t| t.source_name.clone())
                .unwrap_or_default();
            let year_txt = work.as_ref().map(|w| w.year.clone()).unwrap_or_default();
            let current_ep_title = items
                .get(current)
                .map(|it| names.name(it.index).unwrap_or_else(|| it.title.clone()))
                .unwrap_or_default();
            let drawer = view()
                .absolute()
                .top(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .w(px(width))
                .translate_x(move || px(if open.get() { 0.0 } else { width }))
                .transition_transform()
                .duration(move || {
                    if !crate::visual_preview::motion_enabled() {
                        0.0_f32
                    } else if open.get() {
                        180.0
                    } else {
                        140.0
                    }
                })
                .ease_out()
                .pointer_events(move || {
                    if open.get() {
                        PointerEvents::Auto
                    } else {
                        PointerEvents::None
                    }
                })
                .bg(rail_bg())
                .flex_col()
                .z_index(30)
                .child(
                    view()
                        .h(px(48.0))
                        .px(px(16.0))
                        .flex_row()
                        .items_center()
                        .gap(px(16.0))
                        .border_b_1()
                        .border_b_color(hover())
                        .child(rail_tab_btn(
                            "剧集",
                            tab == PanelTab::Episodes,
                            move || {
                                let mut state = player.get();
                                state.panel_tab = PanelTab::Episodes;
                                player.set(state);
                            },
                        ))
                        .child(rail_tab_btn(
                            "片源",
                            tab == PanelTab::Sources,
                            move || {
                                let mut state = player.get();
                                state.panel_tab = PanelTab::Sources;
                                player.set(state);
                            },
                        ))
                        .child(rail_tab_btn(
                            "弹幕",
                            tab == PanelTab::Comments,
                            move || {
                                let mut p = player.get();
                                p.panel_tab = PanelTab::Comments;
                                player.set(p);
                            },
                        ))
                        .child(rail_tab_btn(
                            "字幕",
                            tab == PanelTab::Subtitles,
                            move || {
                                let mut state = player.get();
                                state.panel_tab = PanelTab::Subtitles;
                                player.set(state);
                            },
                        ))
                        .child(view().flex_1())
                        .child(
                            view()
                                .size(px(28.0))
                                .rounded(px(6.0))
                                .items_center()
                                .justify_center()
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Button)
                                .label("关闭面板".to_owned())
                                .hover(|s| s.bg(hover()))
                                .on_press(move || {
                                    let mut state = player.get();
                                    state.panel_open = false;
                                    player.set(state);
                                })
                                .child(icon(Icon::Close, 14.0, muted)),
                        ),
                )
                .child(
                    scroll().flex_1().child(
                        view()
                            .p(px(16.0))
                            .gap(px(14.0))
                            .child(super::site_art::player_backdrop())
                            .child(
                                view()
                                    .gap(px(8.0))
                                    .child(
                                        text(show_title)
                                            .text_size(px(18.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(text_color())
                                            .number_of_lines(2),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .flex_wrap()
                                            .gap(px(6.0))
                                            .children(
                                                (!year_txt.is_empty())
                                                    .then(|| rail_meta_pill(year_txt)),
                                            )
                                            .children(
                                                (!src_name.is_empty())
                                                    .then(|| rail_meta_pill(src_name)),
                                            )
                                            .child(rail_meta_pill(format!(
                                                "共 {} 集",
                                                items.len()
                                            ))),
                                    ),
                            )
                            .child(rail_action_trio(player, subtitles))
                            .children(
                                (chat_enabled && tab != PanelTab::Chat)
                                    .then(|| button("AI 问片", Btn::Secondary, ask)),
                            )
                            .child(if tab == PanelTab::Episodes {
                                view()
                                    .p(px(14.0))
                                    .rounded(px(14.0))
                                    .bg(rail_panel())
                                    .gap(px(10.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                text("选集")
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(text_color()),
                                            )
                                            .child(
                                                text(current_ep_title)
                                                    .text_size(px(11.0))
                                                    .text_color(accent())
                                                    .max_w(px(180.0))
                                                    .truncate()
                                                    .number_of_lines(1),
                                            ),
                                    )
                                    .child(names.editor())
                                    .child(
                                        view().grid().grid_cols(5).gap(px(8.0)).children(
                                            items
                                                .iter()
                                                .enumerate()
                                                .filter(|(_, item)| show(&item.title))
                                                .map(|(i, item)| {
                                                    trial_episode_cell(
                                                        item,
                                                        i == current,
                                                        i,
                                                        phase.get(),
                                                        names.name(item.index),
                                                    )
                                                }),
                                        ),
                                    )
                                    .into_element()
                            } else if tab == PanelTab::Chat && chat_enabled {
                                chat()
                            } else if tab == PanelTab::Comments {
                                comments.controls()
                            } else if tab == PanelTab::Subtitles {
                                view()
                                    .p(px(14.0))
                                    .rounded(px(14.0))
                                    .bg(rail_panel())
                                    .child(subtitles.controls())
                                    .child(subtitles.picture_controls())
                                    .into_element()
                            } else {
                                view()
                                    .gap(px(8.0))
                                    .child(super::pages::speed_controls::controls(open))
                                    .children(
                                        work.map(|w| {
                                            w.candidates
                                                .iter()
                                                .map(|cand| trial_source_card(cand, &player))
                                                .collect::<Vec<_>>()
                                        })
                                        .unwrap_or_default(),
                                    )
                                    .into_element()
                            })
                            .child(
                                view()
                                    .rounded(px(12.0))
                                    .bg(rail_panel())
                                    .p(px(12.0))
                                    .gap(px(8.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .focusable(true)
                                            .focus_visible(keyboard_focus)
                                            .role(AccessibilityRole::Button)
                                            .label("更多工具".to_owned())
                                            .on_press(move || {
                                                more_tools.set(!more_tools.get_untracked())
                                            })
                                            .child(
                                                text("更多工具")
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(text_color()),
                                            )
                                            .child(
                                                text(move || {
                                                    if more_tools.get() {
                                                        "收起 ⌃"
                                                    } else {
                                                        "展开 ⌄"
                                                    }
                                                })
                                                .text_size(px(11.5))
                                                .text_color(muted()),
                                            ),
                                    )
                                    .child(dynamic(move || {
                                        if !more_tools.get() {
                                            return view().into_element();
                                        }
                                        view()
                                            .gap(px(8.0))
                                            .children({
                                                #[cfg(moontv_trial_media)]
                                                {
                                                    Some(
                                                        view()
                                                            .gap(px(8.0))
                                                            .child(
                                                                super::pages::audio_controls::controls(),
                                                            )
                                                            .child(
                                                                super::pages::quality_controls::super_resolution(),
                                                            ),
                                                    )
                                                }
                                                #[cfg(not(moontv_trial_media))]
                                                {
                                                    None::<AnyElement>
                                                }
                                            })
                                            .child(dynamic(move || {
                                                if room_joined.get() {
                                                    super::pages::room_page::controls()
                                                } else {
                                                    view().into_element()
                                                }
                                            }))
                                            .child(super::pages::quality_controls::controls())
                                            .child(super::pages::media_route_controls::controls())
                                            .child(super::pages::offline_page::select_episodes(
                                                player,
                                            ))
                                            .child(work_skip_controls())
                                            .child(super::external_player::controls())
                                            .child(super::pages::cast_controls::controls())
                                            .children(
                                                (state::session().get_untracked().connected()
                                                    && state::session()
                                                        .get_untracked()
                                                        .server_downloads)
                                                    .then(|| {
                                                        button(
                                                            "下载本集到实例",
                                                            Btn::Secondary,
                                                            state::save_current_to_server,
                                                        )
                                                    }),
                                            )
                                            .into_element()
                                    })),
                            ),
                    ),
                );
            return drawer.into_element();
        }
        let width = (window().width.0 * 0.34).clamp(300.0, 380.0);
        let drawer = view()
            .absolute()
            .top(px(0.0))
            .right(px(0.0))
            .bottom(px(100.0))
            .w(px(width))
            .translate_x(move || px(if open.get() { 0.0 } else { width }))
            .transition_transform();
        let drawer = if crate::visual_preview::enabled() {
            drawer
                .duration(move || {
                    if !crate::visual_preview::motion_enabled() {
                        0.0_f32
                    } else if open.get() {
                        190.0
                    } else {
                        150.0
                    }
                })
                .ease_out()
        } else {
            drawer
        };
        drawer
            .pointer_events(move || {
                if open.get() {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .bg(if crate::visual_preview::enabled() {
                preview_surface()
            } else {
                surface()
            })
            .border_l_1()
            .border_l_color(border())
            .flex_col()
            .z_index(30)
            .child(
                view()
                    .h(px(50.0))
                    .px(px(14.0))
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .border_b_1()
                    .border_b_color(line())
                    .children(chat_enabled.then(|| tab_button("问片", tab == PanelTab::Chat, ask)))
                    .child(tab_button("剧集", tab == PanelTab::Episodes, move || {
                        let mut state = player.get();
                        state.panel_tab = PanelTab::Episodes;
                        player.set(state);
                    }))
                    .child(tab_button("片源", tab == PanelTab::Sources, move || {
                        let mut state = player.get();
                        state.panel_tab = PanelTab::Sources;
                        player.set(state);
                    }))
                    .child(tab_button(
                        "字幕",
                        tab == PanelTab::Subtitles,
                        move || {
                            let mut state = player.get();
                            state.panel_tab = PanelTab::Subtitles;
                            player.set(state);
                        },
                    ))
                    .child(view().flex_1())
                    .child(
                        view()
                            .size(px(28.0))
                            .rounded(px(6.0))
                            .items_center()
                            .justify_center()
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label("关闭面板".to_owned())
                            .hover(|s| s.bg(hover()))
                            .on_press(move || {
                                let mut state = player.get();
                                state.panel_open = false;
                                player.set(state);
                            })
                            .child(icon(Icon::Close, 14.0, muted)),
                    ),
            )
            .child(
                scroll()
                    .flex_1()
                    .child(view().p(px(12.0)).gap(px(5.0)).children(
                        if tab == PanelTab::Episodes {
                            items
                                .iter()
                                .enumerate()
                                .filter(|(_, item)| show(&item.title))
                                .map(|(i, item)| episode_row(item, i == current, i))
                                .collect::<Vec<_>>()
                        } else if tab == PanelTab::Subtitles {
                            vec![subtitles.controls(), subtitles.picture_controls()]
                        } else if tab == PanelTab::Chat && chat_enabled {
                            vec![chat()]
                        } else if tab == PanelTab::Comments {
                            vec![comments.controls()]
                        } else {
                            work.map(|work| {
                                work.candidates
                                    .iter()
                                    .map(|candidate| source_row(candidate, &player))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default()
                        },
                    )),
            )
            .into_element()
    })
}

fn tab_button(label: &'static str, active: bool, on_press: impl Fn() + 'static) -> AnyElement {
    view()
        .h(px(30.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .items_center()
        .justify_center()
        .bg(if active {
            raised()
        } else {
            alpha(0x000000, 0.0)
        })
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Tab)
        .label(label)
        .accessibility_state(AccessibilityState {
            selected: active,
            ..AccessibilityState::default()
        })
        .hover(|s| s.bg(hover()))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(11.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { text_color() } else { muted() }),
        )
        .into_element()
}

fn episode_row(item: &state::QueueItem, active: bool, index: usize) -> AnyElement {
    view()
        .h(px(40.0))
        .px(px(9.0))
        .rounded(px(7.0))
        .bg(if active {
            raised()
        } else {
            alpha(0x000000, 0.0)
        })
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(item.title.clone())
        .accessibility_state(AccessibilityState {
            selected: active,
            ..AccessibilityState::default()
        })
        .hover(|s| s.bg(hover()))
        .on_press(move || {
            state::cancel_auto_next();
            state::play_index(index, true);
        })
        .child(
            text(format!("{:02}", item.index + 1))
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { accent() } else { faint() }),
        )
        .child(
            text(item.title.clone())
                .flex_1()
                .text_size(px(11.0))
                .text_color(if active { text_color() } else { muted() })
                .number_of_lines(1),
        )
        .children(active.then(|| view().size(px(4.0)).rounded_full().bg(accent())))
        .into_element()
}

fn source_row(candidate: &Candidate, player: &Signal<state::PlayerState>) -> AnyElement {
    let active = player
        .get_untracked()
        .trace
        .as_ref()
        .is_some_and(|trace| trace.source == candidate.source);
    let source = candidate.source.clone();
    view()
        .p(px(9.0))
        .rounded(px(8.0))
        .bg(if active {
            raised()
        } else {
            alpha(0x000000, 0.0)
        })
        .border_1()
        .border_color(if active {
            accent_border(0.45)
        } else {
            alpha(0x000000, 0.0)
        })
        .gap(px(3.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(candidate.source_name.clone())
        .hover(|s| s.bg(hover()))
        .on_press(move || {
            state::cancel_auto_next();
            state::switch_player_source(source.clone());
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    text(candidate.source_name.clone())
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { text_color() } else { muted() })
                        .number_of_lines(1),
                )
                .children(active.then(|| chip("当前".to_owned(), accent(), demo_tint()))),
        )
        .child(
            text(format!(
                "{} 集{}",
                candidate.episode_count(),
                if candidate.remarks.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", candidate.remarks)
                }
            ))
            .text_size(px(10.0))
            .text_color(faint()),
        )
        .into_element()
}

fn rail_tab_btn(label: &'static str, active: bool, on_press: impl Fn() + 'static) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    view()
        .h(px(32.0))
        .rounded(px(7.0))
        .bg(if trial {
            alpha(0x000000, 0.0)
        } else if active {
            accent_tint()
        } else {
            surface()
        })
        .px(px(if trial { 2.0 } else { 10.0 }))
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Tab)
        .label(label)
        .accessibility_state(AccessibilityState {
            selected: active,
            ..Default::default()
        })
        .hover(|s| s.opacity(0.9))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(14.0))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    if trial {
                        alpha(0xFFFFFF, 1.0)
                    } else {
                        text_color()
                    }
                } else {
                    muted()
                }),
        )
        .into_element()
}

fn work_skip_controls() -> AnyElement {
    let expanded = signal(false);
    view()
        .gap(px(6.0))
        .child(button("本片片头片尾", Btn::Secondary, move || {
            expanded.set(!expanded.get())
        }))
        .child(dynamic(move || {
            if !expanded.get() {
                return view().into_element();
            }
            let p = state::player().get();
            let setting = state::settings().get();
            let intro = p.work_skips.intro.unwrap_or(setting.intro_seconds);
            let outro = p.work_skips.outro.unwrap_or(setting.outro_seconds);
            view()
                .gap(px(5.0))
                .child(
                    text(format!(
                        "片头 {} · 片尾 {}",
                        format_time(intro),
                        format_time(outro)
                    ))
                    .text_color(muted()),
                )
                .child(button(
                    "以当前位置为片头结束",
                    Btn::Secondary,
                    || state::mark_work_skip(Some(true)),
                ))
                .child(button(
                    "以当前位置为片尾开始",
                    Btn::Secondary,
                    || state::mark_work_skip(Some(false)),
                ))
                .child(button("使用默认设置", Btn::Ghost, || {
                    state::mark_work_skip(None)
                }))
                .into_element()
        }))
        .into_element()
}

fn rail_meta_pill(label: String) -> AnyElement {
    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(5.0))
        .bg(rail_panel())
        .child(
            text(label)
                .text_size(px(11.5))
                .text_color(text_color())
                .number_of_lines(1),
        )
        .into_element()
}

fn rail_action_trio(player: Signal<state::PlayerState>, subtitles: LocalSubtitles) -> AnyElement {
    let saved =
        state::trace_candidate().is_some_and(|c| state::library().get().is_favorite(&c.key()));
    view()
        .py(px(10.0))
        .border_t_1()
        .border_t_color(hover())
        .grid()
        .grid_cols(3)
        .gap(px(8.0))
        .child(
            view()
                .py(px(6.0))
                .rounded(px(6.0))
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(if saved { "已收藏" } else { "收藏" })
                .hover(|s| s.bg(hover()))
                .on_press(|| {
                    if let Some(cand) = state::trace_candidate() {
                        state::toggle_favorite(&cand);
                    }
                })
                .child(icon(Icon::Bookmark, 16.0, move || {
                    if saved { accent() } else { text_color() }
                }))
                .child(
                    text(if saved { "已追剧" } else { "追剧收藏" })
                        .text_size(px(11.0))
                        .text_color(if saved { accent() } else { text_color() }),
                ),
        )
        .child(
            view()
                .py(px(6.0))
                .rounded(px(6.0))
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label("切换片源线路".to_owned())
                .hover(|s| s.bg(hover()))
                .on_press(move || {
                    let mut state = player.get();
                    state.panel_tab = PanelTab::Sources;
                    player.set(state);
                })
                .child(icon(Icon::Server, 16.0, text_color))
                .child(
                    text("切换片源")
                        .text_size(px(11.0))
                        .text_color(text_color()),
                ),
        )
        .child(
            view()
                .py(px(6.0))
                .rounded(px(6.0))
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label("选择本地字幕文件".to_owned())
                .hover(|s| s.bg(hover()))
                .on_press(move || {
                    let mut state = player.get();
                    state.panel_tab = PanelTab::Subtitles;
                    player.set(state);
                    subtitles.choose();
                })
                .child(icon(Icon::Film, 16.0, text_color))
                .child(
                    text("本地字幕")
                        .text_size(px(11.0))
                        .text_color(text_color()),
                ),
        )
        .into_element()
}

fn trial_episode_cell(
    item: &state::QueueItem,
    active: bool,
    index: usize,
    phase: PlayPhase,
    name: Option<String>,
) -> AnyElement {
    view()
        .aspect_ratio(1.0)
        .rounded(px(4.0))
        .bg(if active { ep_cell_active() } else { ep_cell() })
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(name.clone().unwrap_or_else(|| item.title.clone()))
        .accessibility_state(AccessibilityState {
            selected: active,
            ..Default::default()
        })
        .hover(move |s| if active { s } else { s.bg(hover()) })
        .on_press(move || {
            state::cancel_auto_next();
            if active && phase == PlayPhase::Failed {
                state::retry();
            } else if !active {
                state::play_index(index, true);
            }
        })
        .child(
            text(format!(
                "{}{}",
                item.index + 1,
                match (active, phase) {
                    (true, PlayPhase::Loading) => " …",
                    (true, PlayPhase::Failed) => " 重试",
                    _ => "",
                }
            ))
            .text_size(px(14.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active { accent() } else { text_color() }),
        )
        .children(name.map(|n| {
            text(n)
                .number_of_lines(1)
                .truncate()
                .text_size(px(10.))
                .text_color(muted())
        }))
        .into_element()
}

fn trial_source_card(candidate: &Candidate, player: &Signal<state::PlayerState>) -> AnyElement {
    let active = player
        .get_untracked()
        .trace
        .as_ref()
        .is_some_and(|trace| trace.source == candidate.source);
    let source = candidate.source.clone();
    view()
        .p(px(11.0))
        .rounded(px(10.0))
        .bg(if active {
            ep_cell_active()
        } else {
            rail_panel()
        })
        .gap(px(4.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(candidate.source_name.clone())
        .accessibility_state(AccessibilityState {
            selected: active,
            ..Default::default()
        })
        .hover(move |s| if active { s } else { s.bg(hover()) })
        .on_press(move || {
            state::cancel_auto_next();
            state::switch_player_source(source.clone());
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    text(candidate.source_name.clone())
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if active { accent() } else { text_color() })
                        .number_of_lines(1),
                )
                .children(active.then(|| {
                    text("当前线路")
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent())
                })),
        )
        .child(
            text(format!(
                "{} 集{}",
                candidate.episode_count(),
                if candidate.remarks.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", candidate.remarks)
                }
            ))
            .text_size(px(10.5))
            .text_color(muted()),
        )
        .into_element()
}
