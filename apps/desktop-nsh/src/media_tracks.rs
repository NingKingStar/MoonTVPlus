//! Audio track selection for the patched Windows trial. COM objects stay on
//! the NSH surface thread; the Rust UI only receives value snapshots.
use nsh_core::storage::Storage;
use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::StructuredStorage::*},
    core::{GUID, Interface},
};

#[derive(Clone, Default, PartialEq)]
pub struct AudioTrack {
    pub id: u32,
    pub name: String,
    pub language: String,
    pub selected: bool,
}
pub fn preference(profile: &str) -> String {
    Storage::get_item(&format!("moontv.nsh.audio-language.{profile}")).unwrap_or_default()
}
pub fn remember(profile: &str, language: &str) {
    let _ = Storage::set_item(
        format!("moontv.nsh.audio-language.{profile}"),
        language.to_owned(),
    );
}
fn attribute<T>(
    engine: &IMFMediaEngineEx,
    index: u32,
    key: &GUID,
    read: impl FnOnce(&PROPVARIANT) -> Option<T>,
) -> Option<T> {
    // Each successful attribute read returns an owned PROPVARIANT.
    let mut v = unsafe { engine.GetStreamAttribute(index, key) }.ok()?;
    let result = read(&v);
    unsafe {
        let _ = PropVariantClear(&mut v);
    };
    result
}
fn label(engine: &IMFMediaEngineEx, i: u32, key: &GUID) -> String {
    attribute(engine, i, key, |v| {
        let mut text = [0u16; 512];
        unsafe { PropVariantToString(v, &mut text) }.ok()?;
        Some(String::from_utf16_lossy(
            &text[..text.iter().position(|c| *c == 0)?],
        ))
    })
    .unwrap_or_default()
}
fn enumerate(engine: &IMFMediaEngineEx) -> Result<Vec<AudioTrack>, String> {
    let n = unsafe { engine.GetNumberOfStreams() }.map_err(|_| "媒体引擎尚未提供轨道")?;
    let mut out = Vec::new();
    for id in 0..n {
        let kind = attribute(engine, id, &MF_MT_MAJOR_TYPE, |v| {
            unsafe { PropVariantToGUID(v) }.ok()
        });
        if kind != Some(MFMediaType_Audio) {
            continue;
        }
        out.push(AudioTrack {
            id,
            name: label(engine, id, &MF_SD_STREAM_NAME),
            language: label(engine, id, &MF_SD_LANGUAGE),
            selected: unsafe { engine.GetStreamSelection(id) }.is_ok_and(|v| v.as_bool()),
        });
    }
    Ok(out)
}
fn change(engine: &IMFMediaEngineEx, rows: &[AudioTrack], id: u32) -> Result<(), String> {
    if !rows.iter().any(|r| r.id == id) {
        return Err("所选音轨已失效".into());
    }
    let result = (|| unsafe {
        for r in rows {
            engine.SetStreamSelection(r.id, r.id == id)?;
        }
        engine.ApplyStreamSelections()
    })();
    if result.is_err() {
        unsafe {
            for r in rows {
                let _ = engine.SetStreamSelection(r.id, r.selected);
            }
            let _ = engine.ApplyStreamSelections();
        }
        return Err("当前解码器无法切换至所选音轨".into());
    }
    Ok(())
}
pub async fn tracks(
    url: &str,
    id: Option<u32>,
    language: String,
) -> Result<Vec<AudioTrack>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    nsh_platform_windows::with_video_engine(url, move |engine| {
        let result = (|| {
            let e = engine
                .ok_or("原媒体已关闭")?
                .cast::<IMFMediaEngineEx>()
                .map_err(|_| "解码器没有轨道接口")?;
            let rows = enumerate(&e)?;
            let target = id.or_else(|| {
                (!language.is_empty())
                    .then(|| rows.iter().find(|r| r.language == language).map(|r| r.id))
                    .flatten()
            });
            if let Some(id) = target
                && !rows.iter().any(|r| r.selected && r.id == id)
            {
                change(&e, &rows, id)?;
                return enumerate(&e);
            }
            Ok(rows)
        })();
        let _ = tx.send(result);
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), rx)
        .await
        .map_err(|_| "读取音轨超时")?
        .map_err(|_| "媒体窗口已关闭")?
}

pub fn apply_preload(url: &str, strategy: crate::model::BufferStrategy) {
    use crate::model::BufferStrategy::*;
    let hint = match strategy {
        Low => MF_MEDIA_ENGINE_PRELOAD_NONE,
        Medium => MF_MEDIA_ENGINE_PRELOAD_METADATA,
        High | Ultra => MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC,
    };
    nsh_platform_windows::with_video_engine(url, move |engine| {
        if let Some(engine) = engine {
            let applied = unsafe { engine.SetPreload(hint).is_ok() && engine.GetPreload() == hint };
            crate::logbook::event(
                "media_preload",
                serde_json::json!({"applied":applied,"strategy":strategy}),
            );
        }
    });
}
