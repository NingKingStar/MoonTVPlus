"""Materialize a QA-only Rust app and SDK from the verified Windows trial build.
Run after scripts/build-windows-trial.ps1 -Check. Only writes below .tmp/hidden-surface-review.
"""
from pathlib import Path
import shutil

APP = Path(__file__).resolve().parents[2]
QA = APP / ".tmp/hidden-surface-review"
SDK = QA / "sdk"
PATCHED = APP / ".tmp/paused-seek/nsh-media"
DEST = QA / "app"
if not PATCHED.is_dir():
    raise SystemExit("Build the patched Windows trial first.")
shutil.copytree(PATCHED, SDK, dirs_exist_ok=True, ignore=shutil.ignore_patterns(".git", "target", "node_modules"))
latest = max((APP / ".tmp/paused-seek").glob("build-*/Cargo.toml"), key=lambda p:p.stat().st_mtime).parent
for name in ("src","assets"):
    shutil.copytree(APP/name,DEST/name,dirs_exist_ok=True)
for name in ("Cargo.toml","Cargo.lock","rust-toolchain.toml","build.rs"):
    shutil.copy2(latest/name,DEST/name)
def replace(path, before, after):
    s = path.read_text("utf-8-sig")
    if s.count(before)!=1:
        raise SystemExit(f"QA binding no longer matches {path.name}")
    path.write_text(s.replace(before,after),encoding="utf8")
def append(path, extra):
    with path.open("a",encoding="utf8") as out:
        out.write("\n"+extra+"\n")
manifest=DEST/"Cargo.toml"
manifest.write_text(manifest.read_text("utf8").replace("../nsh-media/crates/","../sdk/crates/").replace("moontv-appearance-trial","moontv-qa-frame"),encoding="utf8")
append(SDK/"crates/nsh-platform-windows/src/lib.rs", """
/// QA-only readback of the app surface through the NSH offscreen renderer.
pub fn qa_bitmap(path:std::path::PathBuf,scale:Option<f32>){
 let Some(&(key,ui))=input::MAIN_TV_SURFACE.get() else{return;};
 ui.invoke(move||{
   let Some(s)=surface::Surface::by_key(key) else{return;};
   if let Ok(mut frame)=render::snapshot(&s,scale.unwrap_or(window::dpi(s.hwnd()) as f32/96.),None){
       for p in frame.data.chunks_exact_mut(4){
           p.swap(0,2);
           if p[3]>0 && p[3]<255 {let a=p[3] as u32; for c in &mut p[..3]{*c=((u32::from(*c)*255+a/2)/a).min(255) as u8;}}
       }
       if let Some(img)=::image::RgbaImage::from_raw(frame.width,frame.height,frame.data){let temp=path.with_extension("part");if img.save_with_format(&temp,::image::ImageFormat::Png).is_ok(){let _=std::fs::rename(temp,path);}}
   }
 });
}""")
src=DEST/"src"
shutil.copy2(Path(__file__).with_name("native_frames.rs"),src/"qa_frames.rs")
replace(src/"lib.rs","pub mod visual_preview;","pub mod visual_preview;\nmod qa_frames;")
replace(src/"lib.rs","    ui::shell::Shell::element(())","    qa_frames::start();\n    ui::shell::Shell::element(())")
replace(src/"ui/mod.rs","mod appearance;","pub(crate) mod appearance;")
ap=src/"ui/appearance.rs"
replace(ap,"        Self {\n            open: signal(false),","        let menu=Self {\n            open: signal(false),")
replace(ap,"            trigger: element_ref(),\n        }","            trigger: element_ref(),\n        }; QA_MENU.with(|m|m.set(Some(menu)));menu")
append(ap,"thread_local!{static QA_MENU:std::cell::Cell<Option<AppearanceMenu>>=const{std::cell::Cell::new(None)};} pub(crate) fn qa_select(light:bool){QA_MENU.with(|m|m.get().unwrap().select(light));}")
pl=src/"ui/player.rs"
replace(pl,"let quality_menu = signal(false);","let quality_menu = signal(false); QA_QUALITY.with(|v|v.set(Some(quality_menu)));")
replace(pl,"let context_at = signal(None::<(f32, f32)>);","let context_at = signal(None::<(f32, f32)>); QA_CONTEXT.with(|v|v.set(Some(context_at)));")
append(pl,"thread_local!{static QA_QUALITY:std::cell::Cell<Option<Signal<bool>>>=const{std::cell::Cell::new(None)};static QA_CONTEXT:std::cell::Cell<Option<Signal<Option<(f32,f32)>>>>=const{std::cell::Cell::new(None)};} pub(crate) fn qa_quality(v:bool){QA_QUALITY.with(|x|x.get().unwrap().set(v));} pub(crate) fn qa_context(){QA_CONTEXT.with(|x|x.get().unwrap().set(Some((320.,240.))));}")
replace(pl,"let rate_open = signal(false);","let rate_open = signal(false); QA_RATE.with(|v|v.set(Some(rate_open)));")
append(pl,"thread_local!{static QA_RATE:std::cell::Cell<Option<Signal<bool>>>=const{std::cell::Cell::new(None)};} pub(crate) fn qa_rate(open:bool){QA_RATE.with(|v|v.get().unwrap().set(open));}")
replace(pl, "        subtitles\n    }\n\n    fn choose", "        QA_SUBS.with(|s|s.set(Some(subtitles))); subtitles\n    }\n\n    fn choose")
append(pl,"thread_local!{static QA_SUBS:std::cell::Cell<Option<LocalSubtitles>>=const{std::cell::Cell::new(None)};} pub(crate) fn qa_subtitles(path:&std::path::Path){QA_SUBS.with(|s|{let sub=s.get().unwrap(); sub.enabled.set(true); sub.track.set(Some((state::player().get_untracked().load_token,Rc::new(Track::load(path).unwrap()))));});}")

append(pl,"pub(crate) fn qa_has_subtitles()->bool{QA_SUBS.with(|s|s.get().and_then(|x|x.track.get_untracked()).is_some())}")

replace(src/"lib.rs","    qa_frames::start();", """
    std::panic::set_hook(Box::new(|err|{
        if let Some(dir)=std::env::var_os("MOONTV_QA_OUTPUT") {
            let _=std::fs::write(std::path::PathBuf::from(dir).join("failure.txt"),err.to_string());
        }
        std::process::exit(3);
    }));
    qa_frames::start();
""")
