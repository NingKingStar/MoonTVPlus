//! Operates on a decoded D3D11 frame, before NSH draws captions and controls.
use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    sync::{Arc, Mutex, OnceLock},
};
use windows::{
    Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    },
    core::{Interface, PCWSTR, s},
};
type Draw =
    unsafe extern "C" fn(*mut *mut c_void, *mut c_void, u32, *mut *mut c_void, *mut f64) -> i32;
type Close = unsafe extern "C" fn(*mut c_void);
struct Library {
    draw: Draw,
    close: Close,
}
fn library() -> Option<&'static Library> {
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    LIB.get_or_init(|| {
        let path = std::env::current_exe()
            .ok()?
            .parent()?
            .join("runtime/media/moontv-anime4k.dll")
            .canonicalize()
            .ok()?;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Function pointers remain valid for the process lifetime.
        unsafe {
            let h = LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .ok()?;
            Some(Library {
                draw: std::mem::transmute::<unsafe extern "system" fn() -> isize, Draw>(
                    GetProcAddress(h, s!("anime_draw"))?,
                ),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(
                    GetProcAddress(h, s!("anime_close"))?,
                ),
            })
        }
    })
    .as_ref()
}
// Created in the frame callback and released by the source's surface thread.
struct Filter {
    handle: usize,
    api: &'static Library,
}
impl Drop for Filter {
    fn drop(&mut self) {
        unsafe {
            (self.api.close)(self.handle as *mut c_void);
        }
    }
}
#[derive(Clone, Copy, Default)]
enum Feedback {
    #[default]
    Off,
    Pending,
    Active(f64),
    Slow,
    Unavailable,
    Limit,
}
type Status = Arc<Mutex<Feedback>>;
static STATUS: Mutex<Option<Status>> = Mutex::new(None);
pub fn status() -> String {
    let value = STATUS
        .lock()
        .unwrap()
        .as_ref()
        .map(|v| *v.lock().unwrap())
        .unwrap_or_default();
    match value {
        Feedback::Off => "原始视频".into(),
        Feedback::Pending => "等待解码画面".into(),
        Feedback::Active(ms) if ms > 0. => format!("Anime4K CNN · GPU {ms:.1} 毫秒/帧"),
        Feedback::Active(_) => "Anime4K CNN · 正在测量".into(),
        Feedback::Slow => "GPU 连续超出帧预算，本次播放已恢复原画".into(),
        Feedback::Unavailable => "当前设备无法运行超分，已恢复原画".into(),
        Feedback::Limit => "输入尺寸超过超分显存预算，已恢复原画".into(),
    }
}
pub fn apply(url: &str, scale: u32) {
    if url.is_empty() {
        return;
    }
    let status = Arc::new(Mutex::new(Feedback::Off));
    *STATUS.lock().unwrap() = Some(status.clone());
    if !matches!(scale, 150 | 200 | 300 | 400) {
        nsh_platform_windows::set_video_frame_filter(url, None);
        return;
    }
    let Some(api) = library() else {
        *status.lock().unwrap() = Feedback::Unavailable;
        nsh_platform_windows::set_video_frame_filter(url, None);
        return;
    };
    *status.lock().unwrap() = Feedback::Pending;
    let mut filter = Filter { api, handle: 0 };
    let mut slow = 0u8;
    nsh_platform_windows::set_video_frame_filter(
        url,
        Some(Box::new(move |source| {
            let filter = &mut filter;
            let mut instance = filter.handle as *mut c_void;
            let mut texture = std::ptr::null_mut();
            let mut ms = 0.;
            // The DLL returns one owned COM reference to the completed texture.
            let hr = unsafe {
                (filter.api.draw)(&mut instance, source.as_raw(), scale, &mut texture, &mut ms)
            };
            filter.handle = instance as usize;
            if hr < 0 || texture.is_null() {
                *status.lock().unwrap() = if hr as u32 == 0x8007000e {
                    Feedback::Limit
                } else {
                    Feedback::Unavailable
                };
                return None;
            }
            let output = unsafe {
                nsh_platform_windows::windows::Win32::Graphics::Direct3D11::ID3D11Texture2D::from_raw(texture)
            };
            slow = if ms > 42. { slow.saturating_add(1) } else { 0 };
            if slow >= 5 {
                *status.lock().unwrap() = Feedback::Slow;
                None
            } else {
                *status.lock().unwrap() = Feedback::Active(ms);
                Some(output)
            }
        })),
    );
}
