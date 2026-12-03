// Compiled only into the local review executable. Invoked from the normal App owner.
use crate::{demo, state, state::Route, ui};
use nsh_core::{
    desktop::{WindowMode, WindowPlacement},
    element::desktop::current_window,
    geometry::{Bounds, Point, Points, Size},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}
async fn shot(dir: &Path, name: &str) {
    scale_shot(dir, name, None).await;
}
async fn scale_shot(dir: &Path, name: &str, scale: Option<f32>) {
    let path = dir.join(format!("{name}.png"));
    nsh_platform_windows::qa_bitmap(path.clone(), scale);
    for _ in 0..40 {
        pause(50).await;
        if path.is_file() {
            return;
        }
    }
    panic!("frame missing: {name}");
}
fn theme(light: bool) {
    ui::appearance::qa_select(light);
}
fn bounds(w: f32, h: f32) {
    current_window().set_placement(WindowPlacement::new(
        WindowMode::Normal,
        Bounds::new(
            Point::new(Points(20.), Points(20.)),
            Size::new(Points(w), Points(h)),
        ),
    ));
}
pub fn start() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        state::spawn_global(async {
            let dir = PathBuf::from(std::env::var_os("MOONTV_QA_OUTPUT").unwrap());
            pause(2400).await;
            if std::env::var_os("MOONTV_QA_LOGIN_ONLY").is_some() {
                for (name,w,h,light) in [("login-wide-light",1260.,820.,true),("login-narrow-charcoal",1100.,700.,false)] {
                    bounds(w,h);
                    theme(light);
                    state::open_guest_login();
                    pause(500).await;
                    shot(&dir,name).await;
                    state::close_guest_login();
                    pause(300).await;
                }
                std::fs::write(dir.join("complete.txt"),"Windows login modal, demo backdrop, no credentials").unwrap();
                std::process::exit(0);
            }

            if let Ok(address) = std::env::var("MOONTV_VISUAL_INSTANCE") {
                assert_eq!(
                    url::Url::parse(&address).unwrap().host_str(),
                    Some("127.0.0.1")
                );
                let user = std::env::var("MOONTV_VISUAL_USER").unwrap();
                let pass = std::env::var("MOONTV_VISUAL_PASS").unwrap();
                let session = crate::api::login(&address, &user, &pass).await.unwrap();
                state::begin_real_session(
                    address,
                    session.username,
                    session.token,
                    session.server_downloads,
                    session.tv_mode,
                    session.chat,
                );
                if let Ok(endpoint)=std::env::var("MOONTV_VISUAL_CATALOG") {
                    assert_eq!(url::Url::parse(&endpoint).unwrap().host_str(),Some("127.0.0.1"));
                    state::update_settings(|s|{
                        s.channels.set("doubanDataSource","custom").unwrap();
                        s.channels.set("doubanProxyUrl",&format!("{endpoint}/catalog-layout?url=")).unwrap();
                    });
                }
                for (name, w, h, light) in [
                    ("wide-light", 1260., 820., true),
                    ("narrow-charcoal", 1100., 700., false),
                ] {
                    bounds(w, h);
                    theme(light);
                    if std::env::var_os("MOONTV_CATALOG_SAMPLE").is_some() {
                        state::go(Route::Home);pause(3100).await;shot(&dir,&format!("{name}-sample-home")).await;
                        for kind in [crate::discover::MediaKind::Movie,crate::discover::MediaKind::Tv,crate::discover::MediaKind::Anime]{
                            state::go(Route::Channel(kind)); pause(1400).await;shot(&dir,&format!("{name}-sample-{}",kind.key())).await;
                        }
                        continue;
                    }
                    let routes = [
                        ("home", Route::Home),
                        ("library", Route::Discover),
                        ("tv", Route::Channel(crate::discover::MediaKind::Tv)),
                        ("movie", Route::Channel(crate::discover::MediaKind::Movie)),
                        ("show", Route::Channel(crate::discover::MediaKind::Show)),
                        ("anime", Route::Channel(crate::discover::MediaKind::Anime)),
                        ("following", Route::Following),
                        ("editorial", Route::Editorial),
                        ("sources", Route::Sources),
                        ("short", Route::Duanju),
                        ("search", Route::Search),
                        ("favorites", Route::Favorites),
                        ("history", Route::History),
                        ("local-downloads", Route::Offline),
                        ("instance-downloads", Route::Downloads),
                        ("notify", Route::Inbox),
                        ("chat", Route::Chat(None)),
                        ("account", Route::Account),
                        ("admin", Route::Admin),
                        ("rooms", Route::Rooms),
                        ("television", Route::Television),
                        ("live", Route::Live),
                        ("settings", Route::Settings),
                    ];
                    for (page, route) in routes {
                        match route {
                            Route::Sources => state::open_sources(),
                            Route::Duanju => state::open_duanju(),
                            Route::Discover => state::open_discover(),
                            Route::Search => {
                                state::open_search();
                                state::search_for("回声档案");
                            }
                            _ => state::go(route.clone()),
                        }
                        pause(if page == "home" { 3500 } else { 1000 }).await;
                        assert_eq!(state::route(), route);
                        if page == "following" && std::env::var_os("MOONTV_LAYOUT_REVIEW").is_some() {
                            let library=state::library().get_untracked().for_source_scope(false);
                            let entries=library.continue_watching();
                            assert!(entries.iter().any(|p| p.position==37. && p.duration==120. && p.poster.ends_with("/echo-poster.jpg")));
                            assert!(entries.iter().any(|p| p.title.contains("最后一班列车") && p.position==83. && p.poster.is_empty()));
                        }
                        shot(&dir, &format!("{name}-{page}")).await;
                        if page == "library" {
                            for year in ["2026","2025"] {
                                state::discover_set_filter("year",year);pause(450).await;
                                assert_eq!(state::discover_state().get_untracked().filters.year,year);
                                shot(&dir,&format!("{name}-filter-{year}")).await;
                            }
                            state::discover_reset_filters();
                        }
                        if page == "home" {
                            state::open_search_panel();pause(250).await;shot(&dir,&format!("{name}-search-focus")).await;
                            state::set_draft("庆");pause(650).await;shot(&dir,&format!("{name}-search-draft")).await;
                            state::close_search_panel();
                        }
                        if page == "tv" {
                            let instance = state::session().get_untracked();
                            let result = crate::api::source_videos(&instance.base, &instance.token, "fixture-a", "2", 1).await.unwrap();
                            state::open_source_item(result.items.first().unwrap());
                            pause(750).await;
                            shot(&dir, &format!("{name}-detail")).await;
                        }
                    }
                }
                std::fs::write(
                    dir.join("complete.txt"),
                    "real instance dialogs and routes; fixture data",
                )
                .unwrap();
                std::process::exit(0);
            }
            if std::env::var_os("MOONTV_QA_PLAYBACK_ONLY").is_none(){for (wide, w, h) in [("wide", 1260., 820.), ("narrow", 1100., 700.)] {
                bounds(w, h);
                pause(450).await;
                for (mode, light) in [("charcoal", false), ("light", true)] {
                    theme(light);
                    for (name, route) in [
                        ("home", state::Route::Home),
                        ("library", state::Route::Discover),
                        ("favorites", state::Route::Favorites),
                        ("history", state::Route::History),
                        ("settings", state::Route::Settings),
                    ] {
                        state::go(route);
                        pause(450).await;
                        shot(&dir, &format!("{wide}-{mode}-{name}")).await;
                    }
                    state::open_detail(demo::works().into_iter().next().unwrap(), None);
                    pause(650).await;
                    shot(&dir, &format!("{wide}-{mode}-detail")).await;
                    if wide == "narrow" {
                        for percent in [100, 125, 150, 200] {
                            scale_shot(
                                &dir,
                                &format!("raster-{percent}-{mode}-detail"),
                                Some(percent as f32 / 100.),
                            )
                            .await;
                        }
                    }
                }
            }
            }else{state::open_detail(demo::works().into_iter().next().unwrap(),None);pause(500).await;}
            state::update_settings(|s|{s.volume=0.;s.auto_next=true;});
            state::play_selected(0);
            for _ in 0..100 {
                pause(100).await;
                let p = state::player().get_untracked();
                if p.playing && p.duration > 3. && p.position > 0.2 {
                    break;
                }
            }
            let p = state::player().get_untracked();
            assert!(p.playing && p.duration > 3.);
            state::toggle_play();
            pause(450).await;
            state::set_playback_rate(1.5);
            state::player().update(|p| {
                p.panel_open = true;
                p.panel_tab = state::PanelTab::Episodes;
            });
            let token = state::player().get_untracked().load_token;
            // Use the normal Track loader/renderer with a fixture file. The OS picker is separate.
            ui::player::qa_subtitles(&dir.join("fixture.srt"));
            state::seek_by(1. - state::player().get_untracked().position);
            pause(700).await;
            shot(&dir, "paused-before").await;
            state::seek_by(2.);
            state::seek_by(1.);
            pause(800).await;
            let baseline = state::player().get_untracked();
            assert!(!baseline.playing && (baseline.position - 4.).abs() < 0.4);
            for (name, mode) in [
                ("window", WindowMode::Normal),
                ("fullscreen", WindowMode::FullScreen),
            ] {
                current_window().set_mode(mode);
                for _ in 0..25 {
                    pause(100).await;
                    if current_window().state().is_some_and(|w| w.mode == mode) {
                        break;
                    }
                }
                assert_eq!(current_window().state().map(|w| w.mode), Some(mode));
                pause(250).await;
                for (theme_name, light) in [("charcoal", false), ("light", true)] {
                    theme(light);
                    state::player().update(|p| p.panel_open = true);
                    state::player_top_chrome().set(state::PlayerTopChrome(true));
                    state::player_bottom_chrome().set(state::PlayerBottomChrome(true));
                    pause(350).await;
                    shot(&dir, &format!("paused-{name}-{theme_name}")).await;
                    if name == "window" {
                        ui::player::qa_quality(true);ui::player::qa_rate(true);pause(450).await;shot(&dir,&format!("quality-open-{theme_name}")).await;
                        ui::player::qa_rate(false);pause(160).await;shot(&dir,&format!("quality-closed-{theme_name}")).await;
                        ui::player::qa_context();ui::player::qa_rate(true);pause(180).await;shot(&dir,&format!("context-{theme_name}")).await;
                        ui::player::qa_rate(false);pause(160).await;
                        ui::player::qa_quality(false);ui::player::qa_rate(true);pause(220).await;shot(&dir,&format!("rate-open-{theme_name}")).await;
                        ui::player::qa_rate(false);pause(160).await;shot(&dir,&format!("rate-closed-{theme_name}")).await;
                        state::player().update(|p|p.panel_open=false);pause(200).await;shot(&dir,&format!("rail-closed-{theme_name}")).await;
                        state::player().update(|p|p.panel_open=true);pause(200).await;shot(&dir,&format!("rail-restored-{theme_name}")).await;
                        pause(3300).await;
                        assert!(!state::player_bottom_chrome().get_untracked().0 && state::player().get_untracked().panel_open);
                        shot(&dir,&format!("controls-hidden-{theme_name}")).await;
                    }
                    let p = state::player().get_untracked();
                    assert_eq!(p.load_token, token);
                    assert!(!p.playing && (p.position - baseline.position).abs() < 0.25);
                    assert_eq!(state::settings().get_untracked().playback_rate, 1.5);
                }
            }
            current_window().set_mode(WindowMode::Normal);
            state::player().update(|p|p.panel_open=false);
            state::switch_player_source("demo-hls".into());
            for _ in 0..100 {pause(100).await; let p=state::player().get_untracked();if p.load_token!=token && p.duration>4. && p.phase==state::PlayPhase::Ready {break;}}
            let hls=state::player().get_untracked();
            assert!(hls.load_token!=token && !hls.playing && (hls.position-4.).abs()<0.75 && hls.duration>4.);
            assert!(!ui::player::qa_has_subtitles());
            state::switch_player_source("demo-direct".into());
            for _ in 0..100 {pause(100).await; let p=state::player().get_untracked();if p.load_token!=hls.load_token && p.duration>4. && p.phase==state::PlayPhase::Ready{break;}}
            let direct=state::player().get_untracked();
            assert!(!direct.playing && direct.queue.len()==2 && direct.index==0 && direct.duration>4.);
            state::seek_by(direct.duration-0.8-direct.position);pause(350).await;
            state::toggle_play();
            for _ in 0..120 {
                pause(100).await;
                if state::player().get_untracked().auto_in.is_some() { break; }
            }
            assert!(state::player().get_untracked().auto_in.is_some());
            state::cancel_auto_next();
            pause(5500).await;
            let cancelled = state::player().get_untracked();
            assert!(cancelled.index == 0 && cancelled.phase == state::PlayPhase::Ended && cancelled.auto_in.is_none());
            state::start_auto_next();
            for _ in 0..180 {pause(100).await;if state::player().get_untracked().index==1{break;}}
            let next=state::player().get_untracked();assert_eq!(next.index,1,"phase={:?} position={} duration={} countdown={:?} playing={}",next.phase,next.position,next.duration,next.auto_in,next.playing);
            for _ in 0..100 {pause(100).await;if state::player().get_untracked().duration>1.{break;}}
            let last=state::player().get_untracked();assert!(last.duration>1.);
            state::seek_by(last.duration-0.7-last.position);
            for _ in 0..120 {pause(100).await;if state::player().get_untracked().phase==state::PlayPhase::Ended {break;}}
            let ended=state::player().get_untracked();assert!(ended.phase==state::PlayPhase::Ended && ended.index==1 && ended.auto_in.is_none());
            state::toggle_play();
            for _ in 0..70 {pause(100).await;let p=state::player().get_untracked();if p.playing && p.position>0.1 && p.position<3.{break;}}
            let replay=state::player().get_untracked();
            assert!(replay.playing && replay.index==1 && replay.phase==state::PlayPhase::Ready && replay.duration>1. && (0.1..3.).contains(&replay.position), "replay phase={:?} t={} duration={} playing={}", replay.phase, replay.position, replay.duration, replay.playing);
            pause(850).await;
            let advanced = state::player().get_untracked();
            assert!(advanced.playing && advanced.index == 1 && advanced.position > replay.position + 0.3);
            state::update_settings(|s|s.auto_next=false);
            let work=demo::works().into_iter().find(|w|w.candidates.iter().any(|c|c.source=="demo-master")).unwrap();
            state::open_detail(work,Some("demo-master".into()));
            for _ in 0..50 {pause(100).await;if state::detail_state().get_untracked().source=="demo-master" {break;}}
            state::play_selected(0);
            for _ in 0..100 {pause(100).await;let p=state::player().get_untracked();if p.playing && p.duration>5. && p.position>0.2 {break;}}
            assert!(state::player().get_untracked().playing);
            let variants=crate::quality::inspect(crate::media_server::url("master.m3u8")).await.unwrap();
            assert!(variants.len()>=2);
            state::toggle_play();
            state::seek_by(4.-state::player().get_untracked().position);
            pause(650).await;
            ui::player::qa_subtitles(&dir.join("fixture.srt"));
            let previous=state::player().get_untracked().load_token;
            ui::player::qa_quality(true);ui::player::qa_rate(true);pause(550).await;
            shot(&dir,"hls-quality-menu").await;ui::player::qa_rate(false);
            state::switch_quality(variants.iter().find(|v|v.height==Some(180)));
            for _ in 0..100 {pause(100).await;let p=state::player().get_untracked();if p.phase==state::PlayPhase::Ready && p.pending_media_seek.is_none() {break;}}
            let switched=state::player().get_untracked();
            assert_ne!(previous,switched.load_token);
            assert!(switched.quality.is_some() && !switched.playing && (switched.position-4.).abs()<0.8 && ui::player::qa_has_subtitles(),"quality seek position={} phase={:?}",switched.position,switched.phase);
            shot(&dir,"hls-quality-switched").await;
            std::fs::write(dir.join("hls-quality.txt"),format!("variants={} position={} paused=true subtitle=true",variants.len(),switched.position)).unwrap();
            std::fs::write(
                dir.join("complete.txt"),
                format!(
                    "before=1 after={} duration={} rate=1.5 playing=false same_load=true hls_preserved_pause=true cleared_old_subtitle=true cancel_countdown=true auto_next=true replay_from={} replay_to={}",
                    baseline.position, baseline.duration, replay.position, advanced.position
                ),
            )
            .unwrap();
            std::process::exit(0);
        })
    });
}
