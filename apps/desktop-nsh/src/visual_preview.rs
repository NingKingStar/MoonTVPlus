//! Process-local flags for the review build. No production preferences are read.

use std::{path::PathBuf, sync::LazyLock};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Daily,
    Baseline,
    Preview,
    Trial,
    Official,
}

struct Options {
    mode: Mode,
    no_art: bool,
    no_motion: bool,
}

static OPTIONS: LazyLock<Options> = LazyLock::new(|| {
    if official() {
        return Options {
            mode: Mode::Official,
            no_art: true,
            no_motion: false,
        };
    }
    let portable_preview = std::env::current_exe().ok().is_some_and(|exe| {
        exe.file_stem()
            .is_some_and(|name| name == "moontv-visual-preview")
    });
    let portable_trial = std::env::current_exe().ok().is_some_and(|exe| {
        exe.file_stem()
            .is_some_and(|name| name == "moontv-appearance-trial")
    });
    let mut mode = if portable_trial {
        Mode::Trial
    } else if portable_preview {
        Mode::Preview
    } else {
        Mode::Daily
    };
    let mut no_art = false;
    let mut no_motion = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--visual-baseline" {
            mode = Mode::Baseline;
        } else if arg == "--visual-preview" {
            mode = Mode::Preview;
        } else if arg == "--appearance-trial" {
            mode = Mode::Trial;
        } else if arg == "--visual-no-art" {
            no_art = true;
        } else if arg == "--visual-no-motion" {
            no_motion = true;
        }
    }
    Options {
        mode,
        no_art,
        no_motion,
    }
});

pub fn isolated() -> bool {
    OPTIONS.mode != Mode::Daily
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(if modern_shell() {
            "MoonTVPlus-AppearanceTrial"
        } else {
            "MoonTVPlus-VisualPreview"
        })
}

pub fn background() -> bool {
    !official() && isolated() && std::env::args_os().any(|arg| arg == "--visual-background")
}

pub(crate) fn styled() -> bool {
    if modern_shell() {
        return true;
    }
    enabled()
        && matches!(
            crate::state::route(),
            crate::state::Route::Home | crate::state::Route::Detail(_)
        )
}

pub(crate) fn enabled() -> bool {
    matches!(OPTIONS.mode, Mode::Preview | Mode::Trial | Mode::Official)
}

pub fn trial() -> bool {
    OPTIONS.mode == Mode::Trial
}

pub fn modern_shell() -> bool {
    trial() || official()
}

pub const fn official() -> bool {
    option_env!("MOONTV_OFFICIAL_RELEASE").is_some()
}

pub(crate) fn visible_source(base: &str, source: &str) -> bool {
    !official() || !crate::state::public_catalog_base(base) || source != "moontv-original-qa"
}

pub(crate) fn motion_enabled() -> bool {
    enabled() && !OPTIONS.no_motion && !nsh_core::element::reduce_motion()
}

pub(crate) fn art(title: &str, landscape: bool) -> String {
    if !enabled() || OPTIONS.no_art {
        return String::new();
    }
    if trial() {
        if !crate::state::session().get_untracked().demo() {
            return String::new();
        }
        let name = match (title, landscape) {
            ("回声档案", true) => "appearance/echo-wide.jpg",
            ("回声档案", false) => "appearance/echo-poster.jpg",
            ("暮色电台", _) => "appearance/radio-poster.jpg",
            ("远山来信", _) => "appearance/road-poster.jpg",
            ("蓝色航线", _) => "appearance/ship-poster.jpg",
            _ => return String::new(),
        };
        return crate::media_server::url(name);
    }
    let name = match (title, landscape) {
        ("回声档案", true) => "visual/echo-wide.jpg",
        ("回声档案", false) => "visual/echo-poster.jpg",
        ("暮色电台", true) => "visual/radio-wide.jpg",
        ("暮色电台", false) => "visual/radio-poster.jpg",
        _ => return String::new(),
    };
    crate::media_server::url(name)
}

pub(crate) fn seed_progress(library: &mut crate::model::Library) {
    if !isolated() || !library.progress.is_empty() {
        return;
    }
    if let Some(work) = crate::demo::works()
        .into_iter()
        .find(|w| w.title == "回声档案")
        && let Some(candidate) = work.candidates.iter().find(|c| c.source == "demo-direct")
    {
        library.progress.push(crate::model::ProgressEntry {
            key: candidate.key(),
            source: candidate.source.clone(),
            id: candidate.id.clone(),
            title: work.title.clone(),
            year: work.year.clone(),
            source_name: candidate.source_name.clone(),
            episode_index: 1,
            episode_title: "第 2 集 · 余波".to_owned(),
            position: 7.0,
            duration: 12.0,
            total_episodes: 2,
            work_key: work.key(),
            ..Default::default()
        });
    }
}
