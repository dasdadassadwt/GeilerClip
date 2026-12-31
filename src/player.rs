//! Plays a file inside a child window. Windows decodes and draws it on the graphics card.
use std::path::Path;
use windows::{core::*, Win32::{Foundation::*, Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Media::MediaFoundation::*, System::Com::*, UI::WindowsAndMessaging::*}};

/// `wparam`: what happened to the file, as `MF_MEDIA_ENGINE_EVENT`.
pub const MEDIA: u32 = WM_APP + 20;

#[implement(IMFMediaEngineNotify)]
struct Notify(isize, usize);
impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, e: u32, _: usize, _: u32) -> Result<()> { unsafe { let _ = PostMessageW(Some(HWND(self.0 as _)), MEDIA, WPARAM(e as usize), LPARAM(self.1 as isize)); } Ok(()) }
}
pub struct Player { e: IMFMediaEngineEx, /// Tells the messages of this file from those of the one before.
    pub id: usize }
impl Player {
    pub fn open(parent: HWND, child: HWND, id: usize, path: &Path) -> Result<Player> {
        unsafe {
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 3)?;
            let a = a.ok_or(E_FAIL)?;
            let n: IMFMediaEngineNotify = Notify(parent.0 as isize, id).into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &n)?;
            a.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, child.0 as u64)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let e: IMFMediaEngineEx = f.CreateInstance(0, &a)?.cast()?;
            let s = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &HSTRING::from(path))?;
            let _ = e.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC);
            e.SetSourceFromByteStream(&s, &BSTR::from(path.to_string_lossy().as_ref()))?;
            Ok(Player { e, id })
        }
    }
    pub fn at(&self) -> f64 { unsafe { self.e.GetCurrentTime() } }
    pub fn secs(&self) -> f64 { let d = unsafe { self.e.GetDuration() }; if d.is_finite() { d } else { 0.0 } }
    pub fn paused(&self) -> bool { unsafe { self.e.IsPaused().as_bool() } }
    pub fn seeking(&self) -> bool { unsafe { self.e.IsSeeking().as_bool() } }
    pub fn size(&self) -> (u32, u32) { let (mut w, mut h) = (0, 0); unsafe { let _ = self.e.GetNativeVideoSize(Some(&mut w), Some(&mut h)); } (w, h) }
    pub fn play(&self, on: bool) { unsafe { let _ = if on { self.e.Play() } else { self.e.Pause() }; } }
    /// `exact`: the very picture. Otherwise the nearest complete one, which is quicker while dragging.
    pub fn seek(&self, t: f64, exact: bool) { unsafe { let _ = self.e.SetCurrentTimeEx(t.max(0.0), if exact { MF_MEDIA_ENGINE_SEEK_MODE_NORMAL } else { MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE }); } }
    pub fn step(&self, forward: bool) { unsafe { let _ = self.e.FrameStep(forward); } }
    pub fn rate(&self, r: f64) { unsafe { let _ = self.e.SetDefaultPlaybackRate(r); let _ = self.e.SetPlaybackRate(r); } }
    pub fn volume(&self, v: f64) { unsafe { let _ = self.e.SetVolume(v.clamp(0.0, 1.0)); } }
    fn sounds(&self) -> Vec<u32> { unsafe { (0..self.e.GetNumberOfStreams().unwrap_or(0)).filter(|i| self.e.GetStreamAttribute(*i, &MF_MT_MAJOR_TYPE).is_ok_and(|v| { let p = &v.Anonymous.Anonymous; p.vt == windows::Win32::System::Variant::VT_CLSID && !p.Anonymous.puuid.is_null() && *p.Anonymous.puuid == MFMediaType_Audio })).collect() } }
    pub fn tracks(&self) -> usize { self.sounds().len() }
    /// Plays only this sound track, or none.
    pub fn listen(&self, track: Option<usize>) {
        unsafe {
            let _ = self.e.SetMuted(track.is_none());
            let v = self.sounds();
            if let (Some(t), true) = (track, v.len() > 1) { for (i, s) in v.iter().enumerate() { let _ = self.e.SetStreamSelection(*s, i == t); } let _ = self.e.ApplyStreamSelections(); }
        }
    }
    pub fn error(&self) -> Option<HRESULT> { unsafe { self.e.GetError().ok().map(|e| e.GetExtendedErrorCode().err().map_or(E_FAIL, |e| e.code())) } }
    /// The child window has another size now.
    pub fn resized(&self, w: i32, h: i32) { unsafe { let _ = self.e.UpdateVideoStream(None, Some(&RECT { left: 0, top: 0, right: w, bottom: h }), None); } }
}
impl Drop for Player { fn drop(&mut self) { unsafe { let _ = self.e.Shutdown(); } } }
