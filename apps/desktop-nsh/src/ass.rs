use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, mpsc},
};
use windows::{
    Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    },
    core::{PCWSTR, s},
};
type Open = unsafe extern "C" fn(*mut u8, usize) -> *mut c_void;
type Render = unsafe extern "C" fn(*mut c_void, i64, i32, i32, *mut u8, usize) -> i32;
type Close = unsafe extern "C" fn(*mut c_void);
struct Api {
    open: Open,
    render: Render,
    close: Close,
}
static API: OnceLock<Option<Api>> = OnceLock::new();
fn api() -> Option<&'static Api> {
    API.get_or_init(|| {
        // Resolve our own shim and its pinned dependencies only from the
        // application bundle and Windows. The subtitle directory is untrusted.
        let dir = std::env::var_os("MOONTV_ASS_TEST_RUNTIME")
            .filter(|_| cfg!(debug_assertions))
            .map(PathBuf::from)
            .or_else(|| {
                Some(
                    std::env::current_exe()
                        .ok()?
                        .parent()?
                        .join("runtime/subtitles"),
                )
            })?;
        let path = dir.join("moontv-ass.dll").canonicalize().ok()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // The library reference is retained for this process, matching API's lifetime.
        unsafe {
            let h = LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .ok()?;
            Some(Api {
                open: std::mem::transmute::<unsafe extern "system" fn() -> isize, Open>(
                    GetProcAddress(h, s!("caption_open"))?,
                ),
                render: std::mem::transmute::<unsafe extern "system" fn() -> isize, Render>(
                    GetProcAddress(h, s!("caption_render"))?,
                ),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(
                    GetProcAddress(h, s!("caption_close"))?,
                ),
            })
        }
    })
    .as_ref()
}
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Option<Arc<[u8]>>,
    pub at: i64,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Job {
    time: i64,
    w: u32,
    h: u32,
}
#[derive(Debug)]
pub struct Worker {
    kick: mpsc::SyncSender<()>,
    request: Arc<Mutex<Job>>,
    frame: Arc<Mutex<Frame>>,
}
impl PartialEq for Worker {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.frame, &other.frame)
    }
}
impl Worker {
    pub fn new(mut bytes: Vec<u8>) -> Result<Self, &'static str> {
        let api = api().ok_or("包中缺少 ASS 渲染组件，请使用完整试用目录")?;
        let (kick, rx) = mpsc::sync_channel(1);
        let (ready, init) = mpsc::sync_channel(1);
        let frame = Arc::new(Mutex::new(Frame::default()));
        let output = frame.clone();
        let request = Arc::new(Mutex::new(Job::default()));
        let queue = request.clone();
        std::thread::Builder::new()
            .name("moontv-ass-render".into())
            .spawn(move || {
                // A renderer and all its libass pointers belong to this worker.
                let context = unsafe { (api.open)(bytes.as_mut_ptr(), bytes.len()) };
                let _ = ready.send(!context.is_null());
                if context.is_null() {
                    return;
                }
                let mut canvas = Vec::new();
                while rx.recv().is_ok() {
                    let job = *queue.lock().unwrap();
                    if job.w == 0 || job.h == 0 {
                        continue;
                    }
                    canvas.resize(job.w as usize * job.h as usize * 4, 0);
                    let change = unsafe {
                        (api.render)(
                            context,
                            job.time,
                            job.w as i32,
                            job.h as i32,
                            canvas.as_mut_ptr(),
                            canvas.len(),
                        )
                    };
                    let mut f = output.lock().unwrap();
                    f.at = job.time;
                    if change != 0 {
                        f.serial = f.serial.wrapping_add(1);
                        f.width = job.w;
                        f.height = job.h;
                        f.pixels = if change == 1 {
                            Some(Arc::from(canvas.as_slice()))
                        } else {
                            None
                        };
                    }
                }
                unsafe { (api.close)(context) };
            })
            .map_err(|_| "无法启动 ASS 渲染线程")?;
        if init.recv() != Ok(true) {
            return Err("ASS 文件未包含可解析的字幕事件");
        }
        Ok(Self {
            kick,
            request,
            frame,
        })
    }
    pub fn frame(&self, secs: f64, width: u32, height: u32) -> Frame {
        let job = Job {
            time: (secs.max(0.) * 1000.) as i64,
            w: width.clamp(1, 1920),
            h: height.clamp(1, 1920),
        };
        let mut request = self.request.lock().unwrap();
        if *request != job {
            *request = job;
            let _ = self.kick.try_send(());
        }
        drop(request);
        let frame = self.frame.lock().unwrap().clone();
        if frame.at.abs_diff(job.time) > 450 {
            Frame::default()
        } else {
            frame
        }
    }
}

pub fn available() -> bool {
    api().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_renderer_animates_and_seeks_with_transparent_background() {
        if std::env::var_os("MOONTV_ASS_TEST_RUNTIME").is_none() {
            return;
        }
        let source = r#"[Script Info]
ScriptType: v4.00+
PlayResX: 320
PlayResY: 180
[V4+ Styles]
Format: Name,Fontname,Fontsize,PrimaryColour,SecondaryColour,OutlineColour,BackColour,Bold,Italic,Underline,StrikeOut,ScaleX,ScaleY,Spacing,Angle,BorderStyle,Outline,Shadow,Alignment,MarginL,MarginR,MarginV,Encoding
Style: Default,Arial,24,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,5,0,0,0,1
[Events]
Format: Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text
Dialogue: 0,0:00:00.00,0:00:02.00,Default,,0,0,0,,{\move(45,90,260,90)\bord2}测试 ABC
"#;
        let ass = Worker::new(source.as_bytes().to_vec()).unwrap();
        let get = |time: f64| {
            for _ in 0..200 {
                let f = ass.frame(time, 320, 180);
                if f.at == (time * 1000.) as i64 && f.serial > 0 {
                    return f;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("renderer did not return target time");
        };
        let x = |pixels: &[u8]| {
            let mut sum = 0;
            let mut n = 0;
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if p[3] > 128 {
                    sum += i % 320;
                    n += 1;
                }
            }
            assert!(n > 50);
            sum / n
        };
        let first = get(0.25).pixels.unwrap();
        assert_eq!(first[3], 0);
        let end = get(1.75).pixels.unwrap();
        assert!(x(&end) > x(&first) + 100);
        assert!(get(2.5).pixels.is_none());
        assert_eq!(get(0.25).pixels.unwrap(), first);
    }
}
