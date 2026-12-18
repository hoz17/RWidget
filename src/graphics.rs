//! Ownership of the GDI+ objects is confined to the GUI thread.
//! Each canvas wraps a top-down premultiplied BGRA DIB for UpdateLayeredWindow.
use crate::{ini::Section, wide};
use std::{
    mem::{size_of, zeroed},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, GdiPlus::*},
        UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
    },
};

pub struct GdiPlus(usize);
impl GdiPlus {
    pub fn start() -> Result<Self, String> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..unsafe { zeroed() }
        };
        let mut token = 0;
        if unsafe { GdiplusStartup(&mut token, &input, null_mut()) } != 0 {
            return Err("GDI+ không khởi động được".into());
        }
        Result::Ok(Self(token))
    }
}
impl Drop for GdiPlus {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn rect(self) -> RectF {
        RectF {
            X: self.x,
            Y: self.y,
            Width: self.w,
            Height: self.h,
        }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

pub struct Image {
    handle: *mut GpImage,
    pub width: f32,
    pub height: f32,
}
impl Image {
    pub fn load(path: &Path) -> Option<Self> {
        unsafe {
            let mut handle = null_mut();
            if GdipLoadImageFromFile(wide(&path.to_string_lossy()).as_ptr(), &mut handle) != 0 {
                return None;
            }
            let (mut w, mut h) = (0, 0);
            GdipGetImageWidth(handle, &mut w);
            GdipGetImageHeight(handle, &mut h);
            let image = Self {
                handle,
                width: w as f32,
                height: h as f32,
            };
            (w > 0 && h > 0 && (w as u64 * h as u64) <= 32_000_000).then_some(image)
        }
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.handle);
        }
    }
}

pub fn alignment(s: &Section) -> (i32, i32) {
    let a = s.get("stringalign").to_lowercase();
    (
        if a.starts_with("right") {
            2
        } else if a.starts_with("center") {
            1
        } else {
            0
        },
        if a.ends_with("bottom") {
            2
        } else if a.ends_with("center") && a != "center" {
            1
        } else {
            0
        },
    )
}

// A private collection keeps the skin's fonts out of the Windows font registry.
pub struct Fonts(*mut GpFontCollection);
impl Fonts {
    pub fn load(cfg: &crate::ini::Config) -> Self {
        let mut fonts = Self(null_mut());
        let dir = cfg.root.join("@Resources/Fonts");
        let Result::Ok(paths) = std::fs::read_dir(dir) else {
            return fonts;
        };
        for p in paths.flatten().take(32) {
            let path = p.path();
            if !crate::library::ext(&path, "ttf") && !crate::library::ext(&path, "otf") {
                continue;
            }
            let Some(path) = cfg.asset(&path.to_string_lossy()) else {
                continue;
            };
            if std::fs::metadata(&path).map_or(true, |m| m.len() > 16 * 1024 * 1024) {
                continue;
            }
            unsafe {
                if fonts.0.is_null() && GdipNewPrivateFontCollection(&mut fonts.0) != 0 {
                    break;
                }
                GdipPrivateAddFontFile(fonts.0, wide(&path.to_string_lossy()).as_ptr());
            }
        }
        fonts
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GdipDeletePrivateFontCollection(&mut self.0);
            }
        }
    }
}
pub struct Text {
    font: *mut GpFont,
    format: *mut GpStringFormat,
    value: Vec<u16>,
}
impl Text {
    pub fn new(s: &Section, value: &str, fonts: &Fonts) -> Self {
        let mut font = null_mut();
        let mut format = null_mut();
        let style = s.get("stringstyle").to_lowercase();
        let mut flags = 0;
        if style.contains("bold") || s.number("fontweight", 400.) >= 600. {
            flags |= FontStyleBold
        }
        if style.contains("italic") {
            flags |= FontStyleItalic
        }
        let size = s.number("fontsize", 10.).clamp(1., 512.) * 4. / 3.;
        unsafe {
            let requested = match s.get("fontface") {
                f if f.eq_ignore_ascii_case("Roboto-Bold") => {
                    flags |= FontStyleBold;
                    "Roboto"
                }
                f => f,
            };
            for (face, collection) in [
                (if fonts.0.is_null() { "" } else { requested }, fonts.0),
                (requested, null_mut()),
                ("Segoe UI", null_mut()),
                ("Arial", null_mut()),
            ] {
                if face.is_empty() {
                    continue;
                }
                let mut family = null_mut();
                if GdipCreateFontFamilyFromName(wide(face).as_ptr(), collection, &mut family) != 0 {
                    continue;
                }
                let status = GdipCreateFont(family, size, flags, UnitPixel, &mut font);
                GdipDeleteFontFamily(family);
                if status == 0 {
                    break;
                }
            }
            let (h, v) = alignment(s);
            let clip = s.number("clipstring", 0.);
            let mode = if clip == 2. {
                0
            } else if clip == 1. {
                StringFormatFlagsNoWrap
            } else {
                StringFormatFlagsNoWrap | StringFormatFlagsNoClip
            };
            GdipCreateStringFormat(mode, 0, &mut format);
            GdipSetStringFormatAlign(format, h);
            GdipSetStringFormatLineAlign(format, v);
            if clip > 0. {
                GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
            }
        }
        Self {
            font,
            format,
            value: wide(value),
        }
    }
    pub fn measure(&self, c: &Canvas, width: f32) -> (f32, f32) {
        let mut out = unsafe { zeroed::<RectF>() };
        let area = Area::new(0., 0., if width > 0. { width } else { 16384. }, 16384.);
        unsafe {
            GdipMeasureString(
                c.g,
                self.value.as_ptr(),
                -1,
                self.font,
                &area.rect(),
                self.format,
                &mut out,
                null_mut(),
                null_mut(),
            );
        }
        (out.Width.ceil(), out.Height.ceil())
    }
}
impl Drop for Text {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteFont(self.font);
            GdipDeleteStringFormat(self.format);
        }
    }
}

pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    old: HGDIOBJ,
    image: *mut GpBitmap,
    g: *mut GpGraphics,
    pub width: i32,
    pub height: i32,
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.g.is_null() {
                GdipDeleteGraphics(self.g);
            }
            if !self.image.is_null() {
                GdipDisposeImage(self.image.cast());
            }
            if !self.old.is_null() {
                SelectObject(self.dc, self.old);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}
impl Canvas {
    pub fn new(width: i32, height: i32) -> Result<Self, String> {
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || width * height > 16_777_216
        {
            return Err(format!("Kích thước skin không hợp lệ ({width} × {height})"));
        }
        unsafe {
            let mut c = Self {
                dc: CreateCompatibleDC(null_mut()),
                bitmap: null_mut(),
                bits: null_mut(),
                old: null_mut(),
                image: null_mut(),
                g: null_mut(),
                width,
                height,
            };
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..zeroed()
            };
            let mut bits = null_mut();
            c.bitmap = CreateDIBSection(c.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if c.dc.is_null() || c.bitmap.is_null() || bits.is_null() {
                return Err("Không tạo được bitmap".into());
            }
            c.bits = bits.cast();
            c.old = SelectObject(c.dc, c.bitmap);
            const PARGB: i32 = 0x000E200B;
            if GdipCreateBitmapFromScan0(width, height, width * 4, PARGB, bits.cast(), &mut c.image)
                != 0
                || GdipGetImageGraphicsContext(c.image.cast(), &mut c.g) != 0
            {
                return Err("Không tạo được vùng vẽ GDI+".into());
            }
            GdipSetPageUnit(c.g, UnitPixel);
            GdipSetSmoothingMode(c.g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(c.g, TextRenderingHintAntiAliasGridFit);
            GdipSetInterpolationMode(c.g, InterpolationModeHighQualityBicubic);
            Result::Ok(c)
        }
    }
    /// Synchronize pending draws before writing the top-down PARGB surface.
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the DIB owns width * height aligned 32-bit pixels with no
        // row padding. Its lifetime and exclusive access are tied to Canvas.
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize)
        }
    }
    pub fn clear(&self, scale: f32) {
        unsafe {
            GdipResetWorldTransform(self.g);
            GdipGraphicsClear(self.g, 0);
            GdipScaleWorldTransform(self.g, scale, scale, MatrixOrderPrepend);
        }
    }
    pub fn rotate(&self, x: f32, y: f32, degrees: f32) {
        unsafe {
            GdipTranslateWorldTransform(self.g, x, y, MatrixOrderPrepend);
            GdipRotateWorldTransform(self.g, degrees, MatrixOrderPrepend);
            GdipTranslateWorldTransform(self.g, -x, -y, MatrixOrderPrepend);
        }
    }
    pub fn state(&self) -> u32 {
        let mut id = 0;
        unsafe {
            GdipSaveGraphics(self.g, &mut id);
        }
        id
    }
    pub fn restore(&self, id: u32) {
        unsafe {
            GdipRestoreGraphics(self.g, id);
        }
    }
    pub fn show(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) -> Result<(), String> {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let size = SIZE {
                cx: self.width,
                cy: self.height,
            };
            if UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &POINT { x, y },
                &size,
                self.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        Result::Ok(())
    }
    pub fn blit(&self, other: &Self, x: i32, y: i32) -> Result<(), String> {
        unsafe {
            GdipFlush(other.g, FlushIntentionSync);
            let status =
                GdipDrawImageRectI(self.g, other.image.cast(), x, y, other.width, other.height);
            if status != 0 {
                return Err(format!("GDI+ blit {status}"));
            }
        }
        Result::Ok(())
    }
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let png = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            let status = GdipSaveImageToFile(
                self.image.cast(),
                wide(&p.to_string_lossy()).as_ptr(),
                &png,
                null(),
            );
            if status != 0 {
                return Err(format!("Lỗi GDI+ {status} khi lưu {}", p.display()));
            }
        }
        Result::Ok(())
    }
    pub fn text(&self, t: &Text, r: Area, color: u32) {
        unsafe {
            let mut b = null_mut();
            if GdipCreateSolidFill(color, &mut b) != 0 {
                return;
            }
            GdipDrawString(
                self.g,
                t.value.as_ptr(),
                -1,
                t.font,
                &r.rect(),
                t.format,
                b.cast(),
            );
            GdipDeleteBrush(b.cast());
        }
    }
    pub fn gradient(&self, r: Area, c1: u32, c2: u32, angle: f32) {
        unsafe {
            let mut b = null_mut();
            if GdipCreateLineBrushFromRectWithAngle(
                &r.rect(),
                c1,
                c2,
                angle,
                1,
                WrapModeTile,
                &mut b,
            ) != 0
            {
                return;
            }
            GdipFillRectangle(self.g, b.cast(), r.x, r.y, r.w, r.h);
            GdipDeleteBrush(b.cast());
        }
    }
    pub fn rect(&self, r: Area, fill: u32) {
        if fill >> 24 == 0 || r.w <= 0. || r.h <= 0. {
            return;
        }
        unsafe {
            let mut b = null_mut();
            if GdipCreateSolidFill(fill, &mut b) != 0 {
                return;
            }
            GdipFillRectangle(self.g, b.cast(), r.x, r.y, r.w, r.h);
            GdipDeleteBrush(b.cast());
        }
    }
    // Negative radius denotes an ellipse.
    pub fn shape(&self, r: Area, radius: f32, fill: u32, stroke: u32, weight: f32) {
        if r.w <= 0. || r.h <= 0. {
            return;
        }
        unsafe {
            let mut p = null_mut();
            if GdipCreatePath(FillModeWinding, &mut p) != 0 {
                return;
            }
            if radius < 0. {
                GdipAddPathEllipse(p, r.x, r.y, r.w, r.h);
            } else if radius == 0. {
                GdipAddPathRectangle(p, r.x, r.y, r.w, r.h);
            } else {
                let d = (radius * 2.).min(r.w).min(r.h);
                for (x, y, start) in [
                    (r.x, r.y, 180.),
                    (r.x + r.w - d, r.y, 270.),
                    (r.x + r.w - d, r.y + r.h - d, 0.),
                    (r.x, r.y + r.h - d, 90.),
                ] {
                    GdipAddPathArc(p, x, y, d, d, start, 90.);
                }
            }
            GdipClosePathFigure(p);
            let mut b = null_mut();
            if fill >> 24 != 0 && GdipCreateSolidFill(fill, &mut b) == 0 {
                GdipFillPath(self.g, b.cast(), p);
                GdipDeleteBrush(b.cast());
            }
            let mut pen = null_mut();
            if stroke >> 24 != 0
                && weight > 0.
                && GdipCreatePen1(stroke, weight, UnitPixel, &mut pen) == 0
            {
                GdipDrawPath(self.g, pen, p);
                GdipDeletePen(pen);
            }
            GdipDeletePath(p);
        }
    }
    pub fn lines(&self, pts: &[PointF], color: u32, weight: f32) {
        if weight <= 0. || pts.len() < 2 {
            return;
        }
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, weight, UnitPixel, &mut pen) != 0 {
                return;
            }
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.g, pen, pts.as_ptr(), pts.len() as i32);
            GdipDeletePen(pen);
        }
    }
    pub fn arc(&self, r: Area, start: f32, sweep: f32, color: u32, weight: f32) {
        if weight <= 0. || sweep == 0. {
            return;
        }
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, weight, UnitPixel, &mut pen) != 0 {
                return;
            }
            GdipDrawArc(self.g, pen, r.x, r.y, r.w, r.h, start, sweep);
            GdipDeletePen(pen);
        }
    }
    pub fn image(&self, image: &Image, r: Area, src: Area, tint: u32) {
        unsafe {
            let mut attr = null_mut();
            if tint != 0xffffffff && GdipCreateImageAttributes(&mut attr) == 0 {
                let mut matrix = ColorMatrix { m: [0.; 25] };
                for (i, bit) in [16, 8, 0, 24].into_iter().enumerate() {
                    matrix.m[i * 6] = ((tint >> bit) & 255) as f32 / 255.
                }
                matrix.m[24] = 1.;
                GdipSetImageAttributesColorMatrix(
                    attr,
                    ColorAdjustTypeBitmap,
                    1,
                    &matrix,
                    null(),
                    ColorMatrixFlagsDefault,
                );
            }
            GdipDrawImageRectRect(
                self.g,
                image.handle,
                r.x,
                r.y,
                r.w,
                r.h,
                src.x,
                src.y,
                src.w,
                src.h,
                UnitPixel,
                attr,
                0,
                null_mut(),
            );
            if !attr.is_null() {
                GdipDisposeImageAttributes(attr);
            }
        }
    }
}
