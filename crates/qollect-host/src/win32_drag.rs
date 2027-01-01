//! Isolated Windows OLE `DoDragDrop` native drag-out backend (`qollect-host` unsafe boundary).
//!
//! Safety & UX invariants:
//! - Always invoked off-stack via `WM_APP_START_NATIVE_DRAG` (`PostMessageW`) so `DoDragDrop`'s
//!   modal message loop never re-enters GPUI's `App::borrow_mut()` scope.
//! - Locks `HudLifecycleState::in_native_drag` via an RAII guard so blur auto-hide never fires
//!   mid-drag, and calls `ReleaseCapture` before entering OLE.
//! - Advertises `DROPEFFECT_COPY` exclusively (including `Preferred DropEffect`) so dragging
//!   files or managed images onto Explorer never cuts/moves original user files.
//! - Best-effort attaches a crisp `28×28` rounded floating cursor badge via `IDragSourceHelper`.

use std::sync::atomic::{AtomicBool, Ordering};
use parking_lot::Mutex;

/// Minimum pointer displacement (logical DIP) after left-button press before starting a native drag.
pub const NATIVE_DRAG_THRESHOLD_PX: f32 = 6.0;

/// Badge visual tone matching Qollect's mineral semantic palette for the floating drag cursor pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NativeDragBadgeTone {
    #[default]
    PlainText,
    RichText,
    Link,
    Code,
    Image,
    File,
}

/// Platform-agnostic payload passed from the desktop shell to initiate a native OS drag-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeDragPayload {
    Text {
        plain: String,
        html: Option<Vec<u8>>,
        url: Option<String>,
    },
    Files(Vec<String>),
}

impl NativeDragPayload {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text { plain, .. } => plain.is_empty(),
            Self::Files(paths) => paths.iter().all(|p| p.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDragRequest {
    pub payload: NativeDragPayload,
    pub badge_tone: NativeDragBadgeTone,
}

static PENDING_DRAG: Mutex<Option<NativeDragRequest>> = Mutex::new(None);
static DRAG_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Returns `true` when `(dx, dy)` exceeds the native drag-start distance threshold.
pub fn exceeded_drag_threshold(dx: f32, dy: f32) -> bool {
    dx * dx + dy * dy >= NATIVE_DRAG_THRESHOLD_PX * NATIVE_DRAG_THRESHOLD_PX
}

/// Returns `true` while a synchronous Win32 `DoDragDrop` loop is currently active.
pub fn is_native_drag_active() -> bool {
    DRAG_ACTIVE.load(Ordering::SeqCst)
}

/// Stage `request` and post `WM_APP_START_NATIVE_DRAG` to `raw_hwnd` so the OLE modal drag loop
/// begins cleanly on the next Win32 message-loop tick outside GPUI's `App` borrow stack.
pub fn request_native_drag_out(raw_hwnd: usize, request: NativeDragRequest) -> bool {
    if request.payload.is_empty() || DRAG_ACTIVE.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        if raw_hwnd == 0 {
            return false;
        }
        *PENDING_DRAG.lock() = Some(request);
        crate::window_ctl::post_native_drag_start(raw_hwnd);
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = raw_hwnd;
        false
    }
}

/// Encode UTF-8 text as NUL-terminated UTF-16LE bytes (for `CF_UNICODETEXT` / `UniformResourceLocatorW`).
pub fn encode_utf16_nul(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((text.len() + 1) * 2);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Trim trailing NUL padding and append a single NUL terminator (for `HTML Format` / ASCII formats).
pub fn encode_nul_terminated_bytes(raw: &[u8]) -> Option<Vec<u8>> {
    let trimmed = raw.split(|&b| b == 0).next().unwrap_or(raw);
    if trimmed.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(trimmed.len() + 1);
    out.extend_from_slice(trimmed);
    out.push(0);
    Some(out)
}

/// Normalize a single path for Win32 `CF_HDROP`: strip `\\?\` verbatim prefix (which Windows
/// Explorer / Desktop rejects) while continuing to block extended UNC paths (`\\?\UNC\...`).
pub fn normalize_hdrop_path(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case(r"\\?\UNC\") {
        return None;
    }
    let cleaned = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Encode Win32 `CF_HDROP` (`DROPFILES` header + UTF-16LE NUL-separated paths + double NUL).
pub fn encode_cf_hdrop(paths: &[String]) -> Option<Vec<u8>> {
    let valid: Vec<&str> = paths
        .iter()
        .filter_map(|p| normalize_hdrop_path(p))
        .collect();
    if valid.is_empty() {
        return None;
    }
    // Win32 DROPFILES is 20 bytes: pFiles(u32), pt.x(i32), pt.y(i32), fNC(i32), fWide(i32).
    const DROPFILES_HEADER_BYTES: usize = 20;
    let mut out = Vec::with_capacity(DROPFILES_HEADER_BYTES + valid.len() * 64);
    out.extend_from_slice(&(DROPFILES_HEADER_BYTES as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&1i32.to_le_bytes()); // fWide = TRUE
    for path in valid {
        for unit in path.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes()); // Final list terminator
    Some(out)
}

/// Encode Win32 `Preferred DropEffect` payload locked strictly to `DROPEFFECT_COPY` (1).
pub const fn encode_preferred_drop_effect_copy() -> [u8; 4] {
    1u32.to_le_bytes()
}

pub const DRAG_BADGE_DIM: usize = 28;

/// Rasterize an anti-aliased `28×28` premultiplied BGRA floating cursor pill for `IDragSourceHelper`.
pub fn rasterize_drag_badge_bgra(tone: NativeDragBadgeTone) -> Vec<u8> {
    let (r, g, b): (u8, u8, u8) = match tone {
        NativeDragBadgeTone::PlainText => (0x5C, 0x5C, 0x66),
        NativeDragBadgeTone::RichText => (0x0F, 0x76, 0x6E),
        NativeDragBadgeTone::Link => (0x0B, 0x6B, 0xCB),
        NativeDragBadgeTone::Code => (0x6D, 0x5B, 0xD0),
        NativeDragBadgeTone::Image => (0x2E, 0x8B, 0x57),
        NativeDragBadgeTone::File => (0xB4, 0x69, 0x0E),
    };
    let mut buf = vec![0u8; DRAG_BADGE_DIM * DRAG_BADGE_DIM * 4];
    let center = (DRAG_BADGE_DIM as f32 - 1.0) * 0.5;
    let outer_r = 12.2f32;
    let inner_r = 4.2f32;
    for y in 0..DRAG_BADGE_DIM {
        for x in 0..DRAG_BADGE_DIM {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (outer_r + 0.6 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let dot_cov = (inner_r + 0.5 - dist).clamp(0.0, 1.0);
            let ring_cov = if dist > outer_r - 1.2 { 0.35 } else { 0.0 };
            let alpha_f = (cov * 0.90).clamp(0.0, 1.0);
            // Blend white center glyph dot and subtle outer rim over the semantic pill tint.
            let mix_white = (dot_cov * 0.92 + ring_cov * 0.35).clamp(0.0, 1.0);
            let pr = (r as f32 * (1.0 - mix_white) + 255.0 * mix_white) * alpha_f;
            let pg = (g as f32 * (1.0 - mix_white) + 255.0 * mix_white) * alpha_f;
            let pb = (b as f32 * (1.0 - mix_white) + 255.0 * mix_white) * alpha_f;
            let idx = (y * DRAG_BADGE_DIM + x) * 4;
            buf[idx] = pb.round().clamp(0.0, 255.0) as u8;
            buf[idx + 1] = pg.round().clamp(0.0, 255.0) as u8;
            buf[idx + 2] = pr.round().clamp(0.0, 255.0) as u8;
            buf[idx + 3] = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    buf
}

#[cfg(target_os = "windows")]
pub(crate) fn execute_staged_ole_drag_on_ui_thread(raw_hwnd: usize) {
    imp::execute_staged_ole_drag_on_ui_thread(raw_hwnd);
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::mem::ManuallyDrop;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use parking_lot::Mutex;
    use windows::core::{implement, Error, BOOL, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
        E_INVALIDARG, E_NOTIMPL, GlobalFree, HGLOBAL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, SIZE,
        S_FALSE, S_OK,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC,
        IEnumFORMATETC_Impl, IEnumSTATDATA, CLSCTX_INPROC_SERVER, DATADIR_GET, DVASPECT_CONTENT,
        FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize,
        ReleaseStgMedium, DROPEFFECT, DROPEFFECT_COPY,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, VK_LBUTTON};
    use windows::Win32::UI::Shell::{CLSID_DragDropHelper, IDragSourceHelper, SHDRAGIMAGE};

    use super::{
        encode_cf_hdrop, encode_nul_terminated_bytes, encode_preferred_drop_effect_copy,
        encode_utf16_nul, rasterize_drag_badge_bgra, NativeDragBadgeTone, NativeDragPayload,
        DRAG_BADGE_DIM, DRAG_ACTIVE, PENDING_DRAG,
    };

    const MAX_SETDATA_BYTES: usize = 8 * 1024 * 1024;
    const CF_UNICODETEXT: u16 = 13;
    const CF_HDROP: u16 = 15;

    struct DragActiveGuard;
    impl Drop for DragActiveGuard {
        fn drop(&mut self) {
            crate::window_ctl::set_hud_in_native_drag(false);
            DRAG_ACTIVE.store(false, Ordering::SeqCst);
        }
    }

    struct OleInitGuard {
        initialized: bool,
    }
    impl OleInitGuard {
        fn new() -> Option<Self> {
            let hr = unsafe { OleInitialize(None) };
            if hr.is_ok() {
                Some(Self { initialized: true })
            } else {
                None
            }
        }
    }
    impl Drop for OleInitGuard {
        fn drop(&mut self) {
            if self.initialized {
                unsafe {
                    OleUninitialize();
                }
            }
        }
    }

    fn register_format_u16(name: &str) -> Option<u16> {
        let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
        let id = unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) };
        u16::try_from(id).ok().filter(|&v| v != 0)
    }

    #[derive(Clone)]
    struct StoredFormat {
        cf: u16,
        bytes: Vec<u8>,
    }

    fn make_formatetc(cf: u16) -> FORMATETC {
        FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }
    }

    fn alloc_hglobal_bytes(data: &[u8]) -> Result<HGLOBAL, Error> {
        let alloc_len = data.len().max(1);
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, alloc_len)?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err(Error::from(E_INVALIDARG));
            }
            if data.is_empty() {
                *(ptr as *mut u8) = 0;
            } else {
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
            }
            let _ = GlobalUnlock(hmem);
            Ok(hmem)
        }
    }

    #[implement(IEnumFORMATETC)]
    struct QollectEnumFormatEtc {
        formats: Vec<u16>,
        cursor: AtomicUsize,
    }

    impl IEnumFORMATETC_Impl for QollectEnumFormatEtc_Impl {
        fn Next(
            &self,
            celt: u32,
            rgelt: *mut FORMATETC,
            pceltfetched: *mut u32,
        ) -> HRESULT {
            if rgelt.is_null() {
                return E_INVALIDARG;
            }
            let mut fetched = 0u32;
            let requested = celt as usize;
            let start = self.cursor.load(Ordering::Relaxed);
            let avail = self.formats.len().saturating_sub(start);
            let count = requested.min(avail);
            for i in 0..count {
                unsafe {
                    *rgelt.add(i) = make_formatetc(self.formats[start + i]);
                }
                fetched += 1;
            }
            self.cursor.store(start + count, Ordering::Relaxed);
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = fetched;
                }
            }
            if fetched == celt { S_OK } else { S_FALSE }
        }

        fn Skip(&self, celt: u32) -> windows::core::Result<()> {
            let start = self.cursor.load(Ordering::Relaxed);
            let next = start.saturating_add(celt as usize);
            if next <= self.formats.len() {
                self.cursor.store(next, Ordering::Relaxed);
                Ok(())
            } else {
                self.cursor.store(self.formats.len(), Ordering::Relaxed);
                Err(Error::from(S_FALSE))
            }
        }

        fn Reset(&self) -> windows::core::Result<()> {
            self.cursor.store(0, Ordering::Relaxed);
            Ok(())
        }

        fn Clone(&self) -> windows::core::Result<IEnumFORMATETC> {
            let cloned = QollectEnumFormatEtc {
                formats: self.formats.clone(),
                cursor: AtomicUsize::new(self.cursor.load(Ordering::Relaxed)),
            };
            Ok(cloned.into())
        }
    }

    #[implement(IDataObject)]
    struct QollectDataObject {
        entries: Mutex<Vec<StoredFormat>>,
    }

    impl QollectDataObject {
        fn new(entries: Vec<StoredFormat>) -> Self {
            Self {
                entries: Mutex::new(entries),
            }
        }
    }

    impl IDataObject_Impl for QollectDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let req = unsafe { &*pformatetcin };
            if (req.tymed & TYMED_HGLOBAL.0 as u32) == 0 || req.dwAspect != DVASPECT_CONTENT.0 {
                return Err(Error::from(DV_E_FORMATETC));
            }
            let bytes = {
                let guard = self.entries.lock();
                guard
                    .iter()
                    .find(|e| e.cf == req.cfFormat)
                    .map(|e| e.bytes.clone())
            };
            let Some(data) = bytes else {
                return Err(Error::from(DV_E_FORMATETC));
            };
            let hglobal = alloc_hglobal_bytes(&data)?;
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: ManuallyDrop::new(None),
            })
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_INVALIDARG;
            }
            let req = unsafe { &*pformatetc };
            if (req.tymed & TYMED_HGLOBAL.0 as u32) == 0 || req.dwAspect != DVASPECT_CONTENT.0 {
                return DV_E_FORMATETC;
            }
            let has = self.entries.lock().iter().any(|e| e.cf == req.cfFormat);
            if has { S_OK } else { DV_E_FORMATETC }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = std::ptr::null_mut();
                }
            }
            windows::Win32::Foundation::DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            pformatetc: *const FORMATETC,
            pmedium: *const STGMEDIUM,
            frelease: BOOL,
        ) -> windows::core::Result<()> {
            if pformatetc.is_null() || pmedium.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let fmt = unsafe { &*pformatetc };
            let med = unsafe { &*pmedium };
            if med.tymed != TYMED_HGLOBAL.0 as u32 {
                return Err(Error::from(DV_E_FORMATETC));
            }
            let copied = unsafe {
                let hglobal = med.u.hGlobal;
                if hglobal.is_invalid() {
                    None
                } else {
                    let sz = GlobalSize(hglobal);
                    if sz > 0 && sz <= MAX_SETDATA_BYTES {
                        let ptr = GlobalLock(hglobal);
                        if ptr.is_null() {
                            None
                        } else {
                            let bytes = std::slice::from_raw_parts(ptr as *const u8, sz).to_vec();
                            let _ = GlobalUnlock(hglobal);
                            Some(bytes)
                        }
                    } else {
                        None
                    }
                }
            };
            if frelease.as_bool() {
                unsafe {
                    ReleaseStgMedium(pmedium as *mut STGMEDIUM);
                }
            }
            let Some(bytes) = copied else {
                return Err(Error::from(DV_E_FORMATETC));
            };
            let mut guard = self.entries.lock();
            if let Some(existing) = guard.iter_mut().find(|e| e.cf == fmt.cfFormat) {
                existing.bytes = bytes;
            } else {
                guard.push(StoredFormat {
                    cf: fmt.cfFormat,
                    bytes,
                });
            }
            Ok(())
        }

        fn EnumFormatEtc(&self, dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
            if dwdirection != DATADIR_GET.0 as u32 {
                return Err(Error::from(E_NOTIMPL));
            }
            let formats: Vec<u16> = self.entries.lock().iter().map(|e| e.cf).collect();
            let enumerator = QollectEnumFormatEtc {
                formats,
                cursor: AtomicUsize::new(0),
            };
            Ok(enumerator.into())
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: windows::core::Ref<'_, IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }
    }

    #[implement(IDropSource)]
    struct QollectDropSource;

    impl IDropSource_Impl for QollectDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: BOOL,
            grfkeystate: MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            if fescapepressed.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
                return DRAGDROP_S_DROP;
            }
            S_OK
        }

        fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    fn build_ole_entries(payload: &NativeDragPayload) -> Vec<StoredFormat> {
        let mut entries = Vec::new();
        match payload {
            NativeDragPayload::Text { plain, html, url } => {
                if !plain.is_empty() {
                    entries.push(StoredFormat {
                        cf: CF_UNICODETEXT,
                        bytes: encode_utf16_nul(plain),
                    });
                }
                if let Some(raw_html) = html.as_deref() {
                    if let (Some(cf_html), Some(bytes)) = (
                        register_format_u16("HTML Format"),
                        encode_nul_terminated_bytes(raw_html),
                    ) {
                        entries.push(StoredFormat { cf: cf_html, bytes });
                    }
                }
                if let Some(url_str) = url.as_deref().filter(|s| !s.trim().is_empty()) {
                    if let Some(cf_url) = register_format_u16("UniformResourceLocatorW") {
                        entries.push(StoredFormat {
                            cf: cf_url,
                            bytes: encode_utf16_nul(url_str.trim()),
                        });
                    }
                }
            }
            NativeDragPayload::Files(paths) => {
                if let Some(hdrop) = encode_cf_hdrop(paths) {
                    entries.push(StoredFormat {
                        cf: CF_HDROP,
                        bytes: hdrop,
                    });
                }
            }
        }
        if !entries.is_empty() {
            if let Some(cf_effect) = register_format_u16("Preferred DropEffect") {
                entries.push(StoredFormat {
                    cf: cf_effect,
                    bytes: encode_preferred_drop_effect_copy().to_vec(),
                });
            }
        }
        entries
    }

    /// Best-effort attach a `28×28` rounded badge bitmap via Shell `IDragSourceHelper`.
    /// Never fails the drag if Shell COM helper is unavailable.
    unsafe fn attach_drag_badge(data_obj: &IDataObject, tone: NativeDragBadgeTone) {
        let Ok(helper) =
            CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let pixels = rasterize_drag_badge_bgra(tone);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: DRAG_BADGE_DIM as i32,
                biHeight: -(DRAG_BADGE_DIM as i32), // Top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: pixels.len() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(hbmp) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return;
        };
        if hbmp.is_invalid() || bits.is_null() {
            if !hbmp.is_invalid() {
                let _ = DeleteObject(hbmp.into());
            }
            return;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
        let drag_img = SHDRAGIMAGE {
            sizeDragImage: SIZE {
                cx: DRAG_BADGE_DIM as i32,
                cy: DRAG_BADGE_DIM as i32,
            },
            ptOffset: POINT {
                x: (DRAG_BADGE_DIM / 2) as i32,
                y: (DRAG_BADGE_DIM / 2) as i32,
            },
            hbmpDragImage: HBITMAP(hbmp.0),
            crColorKey: COLORREF(0xFFFF_FFFF),
        };
        if helper.InitializeFromBitmap(&drag_img, data_obj).is_err() {
            let _ = DeleteObject(drag_img.hbmpDragImage.into());
        }
    }

    pub(super) fn execute_staged_ole_drag_on_ui_thread(raw_hwnd: usize) {
        let Some(request) = PENDING_DRAG.lock().take() else {
            return;
        };
        if raw_hwnd == 0 || !crate::window_ctl::is_win32_vk_pressed(VK_LBUTTON.0 as u32) {
            return;
        }
        if DRAG_ACTIVE
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        crate::window_ctl::set_hud_in_native_drag(true);
        let _active_guard = DragActiveGuard;

        let entries = build_ole_entries(&request.payload);
        if entries.is_empty() {
            return;
        }
        let Some(_ole_guard) = OleInitGuard::new() else {
            return;
        };

        let _hwnd = HWND(raw_hwnd as *mut _);
        unsafe {
            let _ = ReleaseCapture();
        }
        let data_obj: IDataObject = QollectDataObject::new(entries).into();
        let drop_source: IDropSource = QollectDropSource.into();
        unsafe {
            attach_drag_badge(&data_obj, request.badge_tone);
            let mut performed = DROPEFFECT(0);
            let _ = DoDragDrop(&data_obj, &drop_source, DROPEFFECT_COPY, &mut performed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_threshold_and_payload_encoders_behave_deterministically() {
        assert!(!exceeded_drag_threshold(3.0, 4.0)); // dist = 5 < 6
        assert!(exceeded_drag_threshold(6.0, 0.0));
        assert!(exceeded_drag_threshold(-4.5, 4.5));

        assert_eq!(encode_preferred_drop_effect_copy(), [1, 0, 0, 0]);
        assert_eq!(encode_utf16_nul("A"), vec![b'A', 0, 0, 0]);

        let html = encode_nul_terminated_bytes(b"Version:0.9\r\n<html></html>\0\0").unwrap();
        assert_eq!(html.last(), Some(&0));
        assert_eq!(html.iter().filter(|&&b| b == 0).count(), 1);
        assert!(encode_nul_terminated_bytes(b"\0\0").is_none());

        assert!(encode_cf_hdrop(&[]).is_none());
        assert!(encode_cf_hdrop(&["bad\0path".to_string()]).is_none());
        assert!(encode_cf_hdrop(&[r"\\?\UNC\srv\share\a.png".to_string()]).is_none());
        assert_eq!(normalize_hdrop_path(r"\\?\C:\Users\demo\a.png"), Some(r"C:\Users\demo\a.png"));
        let verbatim_hdrop = encode_cf_hdrop(&[r"\\?\C:\a.png".to_string()]).unwrap();
        let plain_hdrop = encode_cf_hdrop(&[r"C:\a.png".to_string()]).unwrap();
        assert_eq!(verbatim_hdrop, plain_hdrop);
        let hdrop = encode_cf_hdrop(&[r"C:\a.png".to_string(), r"C:\b.txt".to_string()]).unwrap();
        assert_eq!(u32::from_le_bytes([hdrop[0], hdrop[1], hdrop[2], hdrop[3]]), 20);
        assert_eq!(i32::from_le_bytes([hdrop[16], hdrop[17], hdrop[18], hdrop[19]]), 1);
        assert!(hdrop.ends_with(&[0, 0, 0, 0]));

        let bgra = rasterize_drag_badge_bgra(NativeDragBadgeTone::RichText);
        assert_eq!(bgra.len(), DRAG_BADGE_DIM * DRAG_BADGE_DIM * 4);
        // Corner pixel is fully transparent; center pixel is opaque.
        assert_eq!(bgra[3], 0);
        let center_idx = (14 * DRAG_BADGE_DIM + 14) * 4;
        assert!(bgra[center_idx + 3] > 200);
    }
}
