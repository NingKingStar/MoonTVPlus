//! Capture only the item a room owner chooses in the Windows system picker.
//! Raw display pixels remain in memory. Dropping Capture stops its message pump.
use openh264::{
    encoder::Encoder,
    formats::{RgbSliceU8, YUVBuffer},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT},
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    graphics_capture_picker::GraphicsCapturePicker,
    settings::*,
};
#[derive(Clone)]
struct Flags {
    frames: mpsc::SyncSender<Vec<u8>>,
    thread: Arc<Mutex<Option<u32>>>,
    stopped: Arc<AtomicBool>,
}
struct Handler {
    flags: Flags,
    encoder: Encoder,
    last: Option<Instant>,
}
impl GraphicsCaptureApiHandler for Handler {
    type Flags = Flags;
    type Error = String;
    fn new(ctx: Context<Self::Flags>) -> Result<Self, String> {
        {
            let mut thread = ctx.flags.thread.lock().unwrap();
            if ctx.flags.stopped.load(Ordering::Acquire) {
                return Err("已取消共享".into());
            }
            *thread = Some(unsafe { GetCurrentThreadId() });
        }
        Ok(Self {
            flags: ctx.flags,
            encoder: Encoder::new().map_err(|e| e.to_string())?,
            last: None,
        })
    }
    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), String> {
        if self.flags.stopped.load(Ordering::Acquire) {
            control.stop();
            return Ok(());
        }
        if self
            .last
            .is_some_and(|at| at.elapsed() < Duration::from_millis(145))
        {
            return Ok(());
        }
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        if w < 2 || h < 2 {
            return Ok(());
        }
        let scale = (800.0 / w as f64).min(450.0 / h as f64).min(1.);
        let width = ((w as f64 * scale) as usize & !1).max(2);
        let height = ((h as f64 * scale) as usize & !1).max(2);
        let mut buffer = frame.buffer().map_err(|e| e.to_string())?;
        let stride = buffer.row_pitch() as usize;
        let raw = buffer.as_raw_buffer();
        if stride < w * 4 || raw.len() < (h - 1) * stride + w * 4 {
            return Err("系统返回的画面尺寸不一致".into());
        }
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            let row = y * h / height * stride;
            for x in 0..width {
                let i = row + x * w / width * 4;
                rgb.extend_from_slice(&raw[i..i + 3]);
            }
        }
        self.encoder.force_intra_frame();
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (width, height)));
        let encoded = self
            .encoder
            .encode(&yuv)
            .map_err(|e| e.to_string())?
            .to_vec();
        if !encoded.is_empty() {
            let _ = self.flags.frames.try_send(encoded);
        }
        self.last = Some(Instant::now());
        Ok(())
    }
}
pub struct Capture {
    thread: Arc<Mutex<Option<u32>>>,
    stop: Arc<AtomicBool>,
    pub frames: mpsc::Receiver<Vec<u8>>,
    pub ended: mpsc::Receiver<String>,
}
impl Capture {
    pub fn pick() -> std::io::Result<Self> {
        let (tx, frames) = mpsc::sync_channel(2);
        let (done, ended) = mpsc::channel();
        let thread = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let flags = Flags {
            frames: tx,
            thread: thread.clone(),
            stopped: stop.clone(),
        };
        std::thread::Builder::new()
            .name("moontv-display-picker".into())
            .spawn(move || {
                let active = flags.thread.clone();
                let result = (|| {
                    let Some(item) = GraphicsCapturePicker::pick_item()
                        .map_err(|_| "已取消或无法打开共享选择器")?
                    else {
                        return Ok(());
                    };
                    if flags.stopped.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let settings = Settings::new(
                        item,
                        CursorCaptureSettings::Default,
                        DrawBorderSettings::Default,
                        SecondaryWindowSettings::Default,
                        MinimumUpdateIntervalSettings::Default,
                        DirtyRegionSettings::Default,
                        ColorFormat::Rgba8,
                        flags,
                    );
                    Handler::start(settings).map_err(|_| "选定窗口已关闭或系统无法继续捕获")
                })();
                *active.lock().unwrap() = None;
                let _ = done.send(result.err().unwrap_or("共享采集已结束").into());
            })?;
        Ok(Self {
            thread,
            stop,
            frames,
            ended,
        })
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(thread) = self.thread.lock()
            && let Some(id) = *thread
        {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}
