//! Pictures: taking, reading and writing them with what Windows brings.
use crate::gfx::Image;
use std::path::Path;
use windows::{core::*, Win32::{Foundation::*, Graphics::{Gdi::*, Imaging::*}, System::Com::*, UI::Shell::*}};

/// Name, place and whether it is the main one, for every screen.
pub fn screens() -> Vec<(String, RECT, bool)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(m, &mut i as *mut _ as _).as_bool() { let n = i.szDevice.iter().position(|c| *c == 0).unwrap_or(32); (*(l.0 as *mut Vec<(String, RECT, bool)>)).push((String::from_utf16_lossy(&i.szDevice[..n]), i.monitorInfo.rcMonitor, i.monitorInfo.dwFlags & 1 != 0)) }
        true.into()
    }
    let mut v = vec![];
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}
/// The screen as it is, without the capture running.
pub fn screen(name: &str) -> Option<(u32, u32, Vec<u32>)> {
    let v = screens();
    let r = v.iter().find(|s| s.0 == name).or(v.iter().find(|s| s.2))?.1;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut p = std::ptr::null_mut();
        let b = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut p, None, 0);
        let mut out = None;
        if let Ok(b) = b {
            let old = SelectObject(mem, b.into());
            if BitBlt(mem, 0, 0, w, h, Some(dc), r.left, r.top, SRCCOPY).is_ok() { let _ = GdiFlush(); out = Some((w as u32, h as u32, std::slice::from_raw_parts(p as *const u32, (w * h) as usize).iter().map(|p| p | 0xff000000).collect())) }
            SelectObject(mem, old);
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        out
    }
}
fn factory() -> Result<IWICImagingFactory> { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } }
pub fn png(path: &Path, w: u32, h: u32, px: &[u32]) -> Result<()> {
    unsafe {
        let f = factory()?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or(E_FAIL)?;
        fr.Initialize(None)?; fr.SetSize(w, h)?;
        let mut k = GUID_WICPixelFormat24bppBGR;
        fr.SetPixelFormat(&mut k)?;
        let b: Vec<u8> = px.iter().flat_map(|p| [*p as u8, (p >> 8) as u8, (p >> 16) as u8]).collect();
        fr.WritePixels(h, w * 3, &b)?;
        fr.Commit()?; e.Commit()
    }
}
/// Any picture Windows can read, no larger than `max` on its longer side.
pub fn load(path: &Path, max: u32) -> Result<Image> {
    unsafe {
        let f = factory()?;
        let fr = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        fr.GetSize(&mut w, &mut h)?;
        let k = (max as f32 / w.max(h).max(1) as f32).min(1.0);
        let (sw, sh) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let c = f.CreateFormatConverter()?;
        c.Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut b = vec![0u8; (sw * sh * 4) as usize];
        if k < 1.0 { let s = f.CreateBitmapScaler()?; s.Initialize(&c, sw, sh, WICBitmapInterpolationModeFant)?; s.CopyPixels(std::ptr::null(), sw * 4, &mut b)?; } else { c.CopyPixels(std::ptr::null(), sw * 4, &mut b)?; }
        Ok(Image { w: sw as i32, h: sh as i32, px: b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect() })
    }
}
/// The small picture Windows has or makes for a file.
pub fn thumb(path: &Path, w: i32, h: i32) -> Result<Image> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let i: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let b = i.GetImage(SIZE { cx: w, cy: h }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)?;
        let mut m = BITMAP::default();
        GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: m.bmWidth, biHeight: -m.bmHeight, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u32; (m.bmWidth * m.bmHeight) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, m.bmHeight as u32, Some(px.as_mut_ptr() as _), &bi as *const _ as *mut _, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(b.into());
        if n == 0 { return Err(E_FAIL.into()) }
        for p in &mut px { *p |= 0xff000000 }
        Ok(shrink(Image { w: m.bmWidth, h: m.bmHeight, px }, w, h))
    }
}
/// Fills `w` x `h`, cutting off what sticks out.
fn shrink(i: Image, w: i32, h: i32) -> Image {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (ox, oy) = ((i.w as f32 - w as f32 / k) / 2.0, (i.h as f32 - h as f32 / k) / 2.0);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h { for x in 0..w {
        let f = |v: i32, o: f32, m: i32| (((v as f32 / k + o) as i32).clamp(0, m - 1), (((v + 1) as f32 / k + o).ceil() as i32).clamp(1, m));
        let ((a, b), (c, d)) = (f(x, ox, i.w), f(y, oy, i.h));
        let (mut s, mut n) = ([0u32; 3], 0);
        for v in c..d.max(c + 1).min(i.h) { for u in a..b.max(a + 1).min(i.w) { let p = i.px[(v * i.w + u) as usize]; for q in 0..3 { s[q] += p >> (q * 8) & 255 } n += 1 } }
        let n = n.max(1);
        px.push(0xff000000 | s[2] / n << 16 | s[1] / n << 8 | s[0] / n);
    } }
    Image { w, h, px }
}
/// Rounds the upper corners.
pub fn round_top(i: &mut Image, r: f32) {
    for y in 0..(r.ceil() as i32).min(i.h) { for x in 0..(r.ceil() as i32).min(i.w) {
        let (dx, dy) = (r - x as f32 - 0.5, r - y as f32 - 0.5);
        let a = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        if a < 1.0 { for x in [x, i.w - 1 - x] { let p = &mut i.px[(y * i.w + x) as usize]; let f = |k: u32| ((*p >> k & 255) as f32 * a) as u32; *p = f(24) << 24 | f(16) << 16 | f(8) << 8 | f(0) } }
    } }
}
/// Moves a file to the Recycle Bin.
pub fn recycle(path: &Path) -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let go = || -> Result<()> {
            let o: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            o.SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE)?;
            o.DeleteItem(&SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)?, None)?;
            o.PerformOperations()
        };
        go().is_ok() && !path.exists()
    }
}
