//! The graphics card captures, scales and encodes the screen. Pictures never pass through ordinary memory.
use crate::{mp4::{avc1, Head}, ring::SEC, engine::Shared, settings::Settings};
use std::{mem::ManuallyDrop, ptr::null_mut, sync::{atomic::Ordering::Relaxed, Arc}, time::Duration};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct3D::*, Direct3D11::*, Dxgi::{Common::*, *}}, Media::MediaFoundation::*, System::{Performance::*, Threading::*, Variant::VARIANT}}};

/// Now, on the clock that Windows also uses for sound.
pub fn now() -> i64 {
    static F: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let f = *F.get_or_init(|| { let mut f = 0; unsafe { let _ = QueryPerformanceFrequency(&mut f); } f.max(1) });
    let mut t = 0;
    unsafe { let _ = QueryPerformanceCounter(&mut t); }
    (t as i128 * SEC as i128 / f as i128) as i64
}
pub fn pair(a: u32, b: u32) -> u64 { (a as u64) << 32 | b as u64 }

pub struct Gpu { pub dev: ID3D11Device, pub ctx: ID3D11DeviceContext, pub man: IMFDXGIDeviceManager }
impl Gpu {
    pub fn new(a: Option<&IDXGIAdapter1>) -> Result<Gpu> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            let kind = a.map(|a| a.cast::<IDXGIAdapter>()).transpose()?;
            // One picture at a time gains nothing from the driver's helper thread, which costs a fifth of the processor time.
            D3D11CreateDevice(kind.as_ref(), if a.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE }, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx) = (dev.ok_or(E_FAIL)?, ctx.ok_or(E_FAIL)?);
            let _ = ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut man) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut man)?;
            let man = man.ok_or(E_FAIL)?;
            man.ResetDevice(&dev, token)?;
            Ok(Gpu { dev, ctx, man })
        }
    }
    pub fn texture(&self, w: u32, h: u32, format: DXGI_FORMAT, usage: D3D11_USAGE, bind: u32, cpu: u32, data: Option<&[u32]>) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
        let init = data.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        let mut t = None;
        unsafe { self.dev.CreateTexture2D(&d, init.as_ref().map(|i| i as _), Some(&mut t))? }
        t.ok_or(E_FAIL.into())
    }
}

/// Encoder input pictures that go back into the pool once they are encoded.
pub struct Pool(IMFVideoSampleAllocatorEx);
impl Pool {
    pub fn new(g: &Gpu, t: &IMFMediaType) -> Result<Pool> {
        unsafe {
            let mut p = null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut p)?;
            let a = IMFVideoSampleAllocatorEx::from_raw(p);
            a.SetDirectXManager(&g.man)?;
            let mut at = None;
            MFCreateAttributes(&mut at, 2)?;
            let at = at.ok_or(E_FAIL)?;
            at.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32)?;
            at.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            a.InitializeSampleAllocatorEx(2, 12, &at, t)?;
            Ok(Pool(a))
        }
    }
    pub fn get(&self) -> Result<IMFSample> { unsafe { self.0.AllocateSample() } }
}
impl Drop for Pool { fn drop(&mut self) { unsafe { let _ = self.0.UninitializeSampleAllocator(); } } }

/// The graphics card's H.264 encoder.
pub struct Enc { mft: IMFTransform, events: IMFMediaEventGenerator, api: ICodecAPI, need: u32, ended: bool, sets: (Vec<u8>, Vec<u8>), buf: Vec<u8>, pub input: IMFMediaType, w: u32, h: u32 }
impl Enc {
    pub fn new(g: &Gpu, w: u32, h: u32, fps: u32, bits: u32) -> Result<Enc> {
        unsafe {
            let (mut list, mut n) = (null_mut(), 0);
            let (i, o) = (MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 }, MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 });
            MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&i), Some(&o), &mut list, &mut n)?;
            let found: Vec<IMFActivate> = (0..n as usize).filter_map(|i| list.add(i).read()).collect();
            windows::Win32::System::Com::CoTaskMemFree(Some(list as _));
            let mut last = Error::from(MF_E_TOPO_CODEC_NOT_FOUND);
            // Several cards may offer one; the first that takes our device is the right one.
            for a in found { match Self::open(&a, g, w, h, fps, bits) { Ok(e) => return Ok(e), Err(e) => { let _ = a.ShutdownObject(); last = e } } }
            Err(last)
        }
    }
    unsafe fn open(a: &IMFActivate, g: &Gpu, w: u32, h: u32, fps: u32, bits: u32) -> Result<Enc> {
        let mft: IMFTransform = a.ActivateObject()?;
        mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, g.man.as_raw() as usize)?;
        let api: ICodecAPI = mft.cast()?;
        let set = |k: &GUID, v: u32| api.SetValue(k, &VARIANT::from(v));
        let _ = set(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32);
        let _ = set(&CODECAPI_AVEncCommonMeanBitRate, bits);
        let _ = set(&CODECAPI_AVEncCommonMaxBitRate, bits.saturating_mul(3) / 2);
        let _ = set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0);
        // Complete pictures come once a second, when asked for.
        let _ = set(&CODECAPI_AVEncMPVGOPSize, fps * 10);
        let kind = |sub: &GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?; t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?; t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?; t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?; t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?; t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            Ok(t)
        };
        let out = kind(&MFVideoFormat_H264)?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        mft.SetOutputType(0, &out, 0)?;
        let input = kind(&MFVideoFormat_NV12)?;
        mft.SetInputType(0, &input, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(Enc { events: mft.cast()?, api, mft, need: 0, ended: false, sets: Default::default(), buf: vec![], input, w, h })
    }
    /// Known once the first picture is out.
    pub fn head(&self) -> Option<Head> { (self.sets.0.len() > 3 && !self.sets.1.is_empty()).then(|| Head { video: true, name: "Video".into(), scale: 90000, w: self.w, h: self.h, entry: avc1(self.w, self.h, &self.sets.0, &self.sets.1) }) }
    /// Takes finished pictures: complete or not, time, data.
    #[allow(non_upper_case_globals)]
    pub fn pump(&mut self, wait: bool, f: &mut dyn FnMut(&Enc, bool, i64, &[u8])) -> Result<()> {
        unsafe {
            let mut wait = wait;
            while !self.ended {
                let e = match self.events.GetEvent(if wait { MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0) } else { MF_EVENT_FLAG_NO_WAIT }) { Ok(e) => e, Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break, Err(e) => return Err(e) };
                match MF_EVENT_TYPE(e.GetType()? as i32) {
                    METransformNeedInput => { self.need += 1; wait = false }
                    METransformHaveOutput => { if let Some((k, t)) = self.output()? { let b = std::mem::take(&mut self.buf); f(self, k, t, &b); self.buf = b } }
                    METransformDrainComplete => self.ended = true,
                    MEError => return Err(e.GetStatus()?.into()),
                    _ => {}
                }
            }
            Ok(())
        }
    }
    pub fn ready(&self) -> bool { self.need > 0 }
    pub fn feed(&mut self, s: &IMFSample, key: bool) -> Result<()> {
        unsafe {
            if key { self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32))? }
            self.mft.ProcessInput(0, s, 0)?;
        }
        self.need -= 1;
        Ok(())
    }
    pub fn end(&mut self, f: &mut dyn FnMut(&Enc, bool, i64, &[u8])) -> Result<()> { unsafe { self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?; self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?; } while !self.ended { self.pump(true, f)? } Ok(()) }
    unsafe fn output(&mut self) -> Result<Option<(bool, i64)>> {
        let mut o = [MFT_OUTPUT_DATA_BUFFER::default()];
        let mut st = 0;
        let r = self.mft.ProcessOutput(0, &mut o, &mut st);
        let [o] = o;
        drop(ManuallyDrop::into_inner(o.pEvents));
        let s = ManuallyDrop::into_inner(o.pSample);
        if let Err(e) = r {
            if e.code() != MF_E_TRANSFORM_STREAM_CHANGE { return Err(e) }
            let t = self.mft.GetOutputAvailableType(0, 0)?;
            self.mft.SetOutputType(0, &t, 0)?;
            return Ok(None);
        }
        let Some(s) = s else { return Ok(None) };
        let b = s.ConvertToContiguousBuffer()?;
        let (mut p, mut n) = (null_mut(), 0);
        b.Lock(&mut p, None, Some(&mut n))?;
        let key = nals(std::slice::from_raw_parts(p, n as usize), &mut self.buf, &mut self.sets);
        b.Unlock()?;
        Ok(Some((key, s.GetSampleTime()?)))
    }
}
impl Drop for Enc {
    fn drop(&mut self) {
        unsafe { let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0); if let Ok(s) = self.mft.cast::<IMFShutdown>() { let _ = s.Shutdown(); } }
        // Nvidia's encoder leaves a last piece of work with Windows without keeping itself alive for it.
        // shortcut: a fixed wait, there is nothing to ask whether it is done. `--cycle` shows whether it is enough.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Turns start codes into lengths and takes the parameter sets out. Tells whether the picture is complete in itself.
fn nals(b: &[u8], out: &mut Vec<u8>, sets: &mut (Vec<u8>, Vec<u8>)) -> bool {
    out.clear();
    let next = |from: usize| { let mut i = from; while i + 3 <= b.len() { if b[i + 2] > 1 { i += 3 } else if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 { return Some(i) } else { i += 1 } } None };
    let (mut key, mut at) = (false, next(0));
    while let Some(a) = at {
        let e = next(a + 3);
        let mut n = &b[a + 3..e.unwrap_or(b.len())];
        while let [r @ .., 0] = n { n = r }
        at = e;
        let Some(h) = n.first() else { continue };
        match h & 31 { 7 => { sets.0.clear(); sets.0.extend(n) } 8 => { sets.1.clear(); sets.1.extend(n) } 9 => {} t => { key |= t == 5; out.extend((n.len() as u32).to_be_bytes()); out.extend(n) } }
    }
    key
}

/// Scales and converts into what the encoder wants.
pub struct Scaler { vd: ID3D11VideoDevice, vc: ID3D11VideoContext, en: ID3D11VideoProcessorEnumerator, vp: ID3D11VideoProcessor, ins: Vec<(usize, ID3D11VideoProcessorInputView)>, outs: Vec<((usize, u32), ID3D11VideoProcessorOutputView)> }
impl Scaler {
    pub fn new(g: &Gpu, (iw, ih): (u32, u32), (ow, oh): (u32, u32), turned: DXGI_MODE_ROTATION) -> Result<Scaler> {
        unsafe {
            let (vd, vc): (ID3D11VideoDevice, ID3D11VideoContext) = (g.dev.cast()?, g.ctx.cast()?);
            let r = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
            let en = vd.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC { InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, InputFrameRate: r, InputWidth: iw, InputHeight: ih, OutputFrameRate: r, OutputWidth: ow, OutputHeight: oh, Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED })?;
            let vp = vd.CreateVideoProcessor(&en, 0)?;
            let c: ID3D11VideoContext1 = vc.cast()?;
            c.VideoProcessorSetStreamColorSpace1(&vp, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            c.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            // Drivers like to "improve" pictures; a recording shows what was there.
            vc.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            let side = matches!(turned, DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270);
            if turned.0 > 1 { vc.VideoProcessorSetStreamRotation(&vp, 0, true, D3D11_VIDEO_PROCESSOR_ROTATION(turned.0 - 1)) }
            let (w, h) = if side { (ih, iw) } else { (iw, ih) };
            let k = (ow as f64 / w as f64).min(oh as f64 / h as f64);
            let (dw, dh) = (((w as f64 * k).round() as i32 + 1) & !1, ((h as f64 * k).round() as i32 + 1) & !1);
            let (x, y) = ((ow as i32 - dw) / 2 & !1, (oh as i32 - dh) / 2 & !1);
            vc.VideoProcessorSetStreamDestRect(&vp, 0, true, Some(&RECT { left: x, top: y, right: (x + dw).min(ow as i32), bottom: (y + dh).min(oh as i32) }));
            Ok(Scaler { vd, vc, en, vp, ins: vec![], outs: vec![] })
        }
    }
    pub fn run(&mut self, from: &ID3D11Texture2D, to: &IMFSample) -> Result<()> {
        unsafe {
            let b: IMFDXGIBuffer = to.GetBufferByIndex(0)?.cast()?;
            let mut p = null_mut();
            b.GetResource(&ID3D11Texture2D::IID, &mut p)?;
            let (tex, sub) = (ID3D11Texture2D::from_raw(p), b.GetSubresourceIndex()?);
            let ik = from.as_raw() as usize;
            if !self.ins.iter().any(|x| x.0 == ik) {
                let mut v = None;
                self.vd.CreateVideoProcessorInputView(from, &self.en, &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() }, Some(&mut v))?;
                self.ins.push((ik, v.ok_or(E_FAIL)?));
            }
            let ok = (tex.as_raw() as usize, sub);
            if !self.outs.iter().any(|x| x.0 == ok) {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut d);
                let desc = if d.ArraySize > 1 { D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: sub, ArraySize: 1 } } } } else { D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() } };
                let mut v = None;
                self.vd.CreateVideoProcessorOutputView(&tex, &self.en, &desc, Some(&mut v))?;
                self.outs.push((ok, v.ok_or(E_FAIL)?));
            }
            let (i, o) = (&self.ins.iter().find(|x| x.0 == ik).unwrap().1, &self.outs.iter().find(|x| x.0 == ok).unwrap().1);
            let mut s = [D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(Some(i.clone())), ..Default::default() }];
            let r = self.vc.VideoProcessorBlt(&self.vp, o, 0, &s);
            ManuallyDrop::drop(&mut s[0].pInputSurface);
            r
        }
    }
}

struct Pointer { shown: bool, x: i32, y: i32, w: u32, h: u32, view: Option<ID3D11ShaderResourceView>, buf: Vec<u8> }
struct Painter { vs: ID3D11VertexShader, ps: ID3D11PixelShader, blend: ID3D11BlendState, place: ID3D11Buffer }
/// One screen, as Windows puts it together.
struct Screen { g: Gpu, dup: IDXGIOutputDuplication, w: u32, h: u32, turned: DXGI_MODE_ROTATION, own: ID3D11Texture2D, comp: ID3D11Texture2D, target: ID3D11RenderTargetView, paint: Painter, ptr: Pointer, held: bool }
impl Screen {
    fn open(name: &str) -> Result<Screen> {
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut pick = None;
            for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) { for o in (0..).map_while(|i| a.EnumOutputs(i).ok()) {
                let d = o.GetDesc()?;
                let n = String::from_utf16_lossy(&d.DeviceName);
                let main = d.DesktopCoordinates.left == 0 && d.DesktopCoordinates.top == 0;
                if n.trim_end_matches('\0') == name || main && pick.is_none() { let hit = !main || n.trim_end_matches('\0') == name; if pick.is_none() || hit { pick = Some((a.clone(), o, d)) } }
            } }
            // A screen that was unplugged: the main one instead.
            let (a, o, d) = pick.ok_or(DXGI_ERROR_NOT_FOUND)?;
            let g = Gpu::new(Some(&a))?;
            // Keeps the pace when a game takes all the card has. Not allowed everywhere.
            let _ = g.dev.cast::<IDXGIDevice>()?.SetGPUThreadPriority(7);
            let dup = o.cast::<IDXGIOutput1>()?.DuplicateOutput(&g.dev)?;
            let m = dup.GetDesc().ModeDesc;
            let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
            let tex = || g.texture(m.Width, m.Height, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, bind, 0, None);
            let (own, comp) = (tex()?, tex()?);
            let mut target = None;
            g.dev.CreateRenderTargetView(&comp, None, Some(&mut target))?;
            let (mut vs, mut ps, mut blend, mut place) = (None, None, None, None);
            g.dev.CreateVertexShader(include_bytes!("../res/cursor_vs.cso"), None, Some(&mut vs))?;
            g.dev.CreatePixelShader(include_bytes!("../res/cursor_ps.cso"), None, Some(&mut ps))?;
            let mut b = D3D11_BLEND_DESC::default();
            b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_SRC_ALPHA, DestBlend: D3D11_BLEND_INV_SRC_ALPHA, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_ONE, BlendOpAlpha: D3D11_BLEND_OP_MAX, RenderTargetWriteMask: 15 };
            g.dev.CreateBlendState(&b, Some(&mut blend))?;
            g.dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut place))?;
            Ok(Screen { dup, w: m.Width, h: m.Height, turned: d.Rotation, own, comp, target: target.ok_or(E_FAIL)?, paint: Painter { vs: vs.ok_or(E_FAIL)?, ps: ps.ok_or(E_FAIL)?, blend: blend.ok_or(E_FAIL)?, place: place.ok_or(E_FAIL)? }, ptr: Pointer { shown: false, x: 0, y: 0, w: 0, h: 0, view: None, buf: vec![] }, held: false, g })
        }
    }
    /// Takes over what changed. `false`: the screen looks as before.
    fn grab(&mut self, wait: u32) -> Result<bool> {
        unsafe {
            let (mut i, mut r) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(wait, &mut i, &mut r) { Ok(()) => {} Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false), Err(e) => return Err(e) }
            let mut new = false;
            if i.LastPresentTime != 0 { if let Some(r) = r { self.g.ctx.CopyResource(&self.own, &r.cast::<ID3D11Texture2D>()?); new = true; self.held = true } }
            if i.LastMouseUpdateTime != 0 {
                let p = &mut self.ptr;
                let shown = i.PointerPosition.Visible.as_bool();
                new |= shown || p.shown;
                (p.shown, p.x, p.y) = (shown, i.PointerPosition.Position.x, i.PointerPosition.Position.y);
            }
            if i.PointerShapeBufferSize > 0 {
                let p = &mut self.ptr;
                p.buf.resize(i.PointerShapeBufferSize as usize, 0);
                let (mut need, mut s) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
                if self.dup.GetFramePointerShape(p.buf.len() as u32, p.buf.as_mut_ptr() as _, &mut need, &mut s).is_ok() {
                    let (w, h, px) = pointer(&s, &p.buf);
                    if w > 0 && h > 0 {
                        let t = self.g.texture(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_IMMUTABLE, D3D11_BIND_SHADER_RESOURCE.0 as u32, 0, Some(&px))?;
                        let mut v = None;
                        self.g.dev.CreateShaderResourceView(&t, None, Some(&mut v))?;
                        (p.w, p.h, p.view) = (w, h, v);
                    }
                }
            }
            let _ = self.dup.ReleaseFrame();
            Ok(new && self.held)
        }
    }
    fn picture(&self) -> &ID3D11Texture2D {
        let p = &self.ptr;
        let (true, Some(v)) = (p.shown, &p.view) else { return &self.own };
        unsafe {
            let c = &self.g.ctx;
            c.CopyResource(&self.comp, &self.own);
            let (sx, sy) = (2.0 / self.w as f32, 2.0 / self.h as f32);
            let at = [p.x as f32 * sx - 1.0, 1.0 - p.y as f32 * sy, (p.x + p.w as i32) as f32 * sx - 1.0, 1.0 - (p.y + p.h as i32) as f32 * sy];
            c.UpdateSubresource(&self.paint.place, 0, None, at.as_ptr() as _, 0, 0);
            c.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            c.OMSetBlendState(&self.paint.blend, None, u32::MAX);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.w as f32, Height: self.h as f32, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.paint.vs, None); c.VSSetConstantBuffers(0, Some(&[Some(self.paint.place.clone())]));
            c.PSSetShader(&self.paint.ps, None); c.PSSetShaderResources(0, Some(&[Some(v.clone())]));
            c.Draw(4, 0);
            c.OMSetRenderTargets(None, None);
        }
        &self.comp
    }
    /// The current picture in ordinary memory, for screenshots.
    fn read(&self) -> Result<(u32, u32, Vec<u32>)> {
        unsafe {
            let t = self.g.texture(self.w, self.h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, None)?;
            self.g.ctx.CopyResource(&t, &self.own);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.g.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut v = Vec::with_capacity((self.w * self.h) as usize);
            for y in 0..self.h as usize { v.extend(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize) as *const u32, self.w as usize).iter().map(|p| p | 0xff000000)) }
            self.g.ctx.Unmap(&t, 0);
            Ok((self.w, self.h, v))
        }
    }
}
/// Windows has three kinds of pointers. Those that invert what is below are drawn white with a dark edge.
fn pointer(s: &DXGI_OUTDUPL_POINTER_SHAPE_INFO, b: &[u8]) -> (u32, u32, Vec<u32>) {
    let (w, pitch) = (s.Width as usize, s.Pitch as usize);
    let word = |x: usize, y: usize| b.get(y * pitch + x * 4..y * pitch + x * 4 + 4).map_or(0, |p| u32::from_le_bytes(p.try_into().unwrap()));
    if s.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
        let h = s.Height as usize / 2;
        let bit = |x: usize, y: usize| b.get(y * pitch + x / 8).is_some_and(|v| v >> (7 - x % 8) & 1 != 0);
        let inv = |x: usize, y: usize| x < w && y < h && bit(x, y) && bit(x, y + h);
        return (s.Width, h as u32, (0..w * h).map(|i| { let (x, y) = (i % w, i / w); match (bit(x, y), bit(x, y + h)) { (false, false) => 0xff000000, (false, true) | (true, true) => 0xffffffff, _ => if inv(x + 1, y) || inv(x, y + 1) || x > 0 && inv(x - 1, y) || y > 0 && inv(x, y - 1) { 0xff000000 } else { 0 } } }).collect());
    }
    let masked = s.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32;
    (s.Width, s.Height, (0..w * s.Height as usize).map(|i| { let p = word(i % w, i / w); if !masked { p } else if p >> 24 == 0 { p | 0xff000000 } else if p & 0xffffff == 0 { 0 } else { 0xffffffff } }).collect())
}

/// Wakes up exactly on time without keeping the processor busy.
struct Timer(HANDLE);
impl Timer {
    fn new() -> Result<Timer> { unsafe { Ok(Timer(CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?)) } }
    fn wait(&self, ticks: i64) { if ticks > 0 { unsafe { let _ = SetWaitableTimer(self.0, &-ticks, 0, None, None, false); WaitForSingleObject(self.0, 1000); } } }
}
impl Drop for Timer { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

pub fn size(set: &Settings, w: u32, h: u32) -> (u32, u32) { if set.height == 0 || set.height >= h { (w & !1, h & !1) } else { (((w as u64 * set.height as u64 / h as u64) as u32 + 1) & !1, set.height & !1) } }

/// Runs until `sh.stop`. A lost screen (locked PC, changed resolution) is picked up again.
pub fn run(set: &Settings, sh: &Arc<Shared>) -> Result<()> {
    let timer = Timer::new()?;
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL); }
    let mut scr = Screen::open(&set.display)?;
    let flip = matches!(scr.turned, DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270);
    let (ow, oh) = if flip { size(set, scr.h, scr.w) } else { size(set, scr.w, scr.h) };
    'device: loop {
        let mut enc = Enc::new(&scr.g, ow, oh, set.fps, set.bitrate(ow, oh))?;
        let pool = Pool::new(&scr.g, &enc.input)?;
        let mut scale = Scaler::new(&scr.g, (scr.w, scr.h), (ow, oh), scr.turned)?;
        let step = SEC / set.fps as i64;
        let (mut next, mut last_key, mut last) = (now(), i64::MIN / 2, 0);
        let mut store = |e: &Enc, key: bool, t: i64, d: &[u8]| {
            if key { if let Some(h) = e.head() { let mut m = sh.heads.lock().unwrap(); if m[0].as_ref() != Some(&h) { m[0] = Some(h) } } }
            sh.ring.lock().unwrap().push(0, key, t, &[d]);
        };
        while !sh.stop.load(Relaxed) {
            let t = now();
            next += step;
            // After a hiccup carry on from now instead of catching up.
            if next < t { next = t }
            timer.wait(next - t);
            // The next picture is often a moment away. Not waiting for it would skip every third at 120 a second.
            let r = scr.grab(500 / set.fps);
            if let Err(e) = &r {
                // The screen is gone for the moment: another resolution, a locked PC, a driver restart.
                sh.lost.store(true, Relaxed);
                loop {
                    if sh.stop.load(Relaxed) { return Ok(()) }
                    std::thread::sleep(Duration::from_millis(300));
                    if e.code() == E_INVALIDARG { return r.map(|_| ()) }
                    if let Ok(s) = Screen::open(&set.display) { let _ = enc.end(&mut store); drop(enc); scr = s; sh.lost.store(false, Relaxed); continue 'device }
                }
            }
            let at = now() - sh.zero;
            enc.pump(false, &mut store)?;
            if let Some(tx) = sh.shot.lock().unwrap().take() { let _ = tx.send(if scr.held { scr.read().ok() } else { None }); }
            // Every second a complete picture, even if nothing moves: clips start there.
            let key = at - last_key >= SEC - step / 2;
            if !(r? || key) || !scr.held { continue }
            // Under load the encoder may need a moment for the picture before.
            for _ in 0..1000 / set.fps { if enc.ready() { break } timer.wait(10_000); enc.pump(false, &mut store)? }
            if !enc.ready() { sh.late.fetch_add(1, Relaxed); continue }
            let Ok(s) = pool.get() else { sh.late.fetch_add(1, Relaxed); continue };
            scale.run(scr.picture(), &s)?;
            let at = at.max(last + 1);
            unsafe { s.SetSampleTime(at)?; s.SetSampleDuration(step)?; }
            enc.feed(&s, key)?;
            if key { last_key = at }
            last = at;
        }
        // The encoder may still work on pictures of the pool, so it ends first.
        let _ = enc.end(&mut store);
        drop(enc);
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_codes() {
        let (mut o, mut s) = (vec![], Default::default());
        assert!(nals(&[0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 1, 0x68, 9, 0, 0, 0, 1, 0x65, 0, 0, 3, 1, 7], &mut o, &mut s));
        assert_eq!((o, s), (vec![0, 0, 0, 6, 0x65, 0, 0, 3, 1, 7], (vec![0x67, 1, 2, 3], vec![0x68, 9])));
    }
    #[test]
    fn sizes() {
        let s = |h, a, b| size(&Settings { height: h, ..Default::default() }, a, b);
        assert_eq!((s(1080, 2560, 1440), s(0, 1367, 769), s(1440, 1920, 1080), s(1080, 3440, 1440)), ((1920, 1080), (1366, 768), (1920, 1080), (2580, 1080)));
    }
}
