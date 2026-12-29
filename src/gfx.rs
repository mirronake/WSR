use std::cell::RefCell;
use std::ops::Range;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
};
use windows::core::{BOOL, Interface, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::theme::Color;

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Input,
    Name,
    Strong,
    Caption,
    Path,
    Title,
    Icon,
    IconSmall,
    IconMenu,
    IconBig,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

struct Fonts {
    factory: IDWriteFactory,
    formats: [Option<IDWriteTextFormat>; Style::IconBig as usize + 1],
}

thread_local! {
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

pub fn forget() {
    FONTS.set(None);
}

impl Fonts {
    fn new() -> Result<Self> {
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)? };
        Ok(Self { factory, formats: Default::default() })
    }

    fn format(&mut self, style: Style) -> Result<IDWriteTextFormat> {
        const TEXT: PCWSTR = w!("Segoe UI Variable Text");
        const ICONS: PCWSTR = w!("Segoe Fluent Icons");
        if let Some(format) = &self.formats[style as usize] {
            return Ok(format.clone());
        }
        let (family, weight, size) = match style {
            Style::Input => (TEXT, 400, 15.0),
            Style::Name => (TEXT, 400, 14.0),
            Style::Strong => (TEXT, 600, 13.0),
            Style::Caption | Style::Path => (TEXT, 400, 12.0),
            Style::Title => (TEXT, 600, 18.0),
            Style::Icon => (ICONS, 400, 16.0),
            Style::IconSmall => (ICONS, 400, 12.0),
            Style::IconMenu => (ICONS, 400, 15.0),
            Style::IconBig => (ICONS, 400, 40.0),
        };
        let format = unsafe {
            let format = self.factory.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            if style != Style::Input {
                let (delimiter, count) = if style == Style::Path { (u32::from(b'\\'), 1) } else { (0, 0) };
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter,
                    delimiterCount: count,
                };
                format.SetTrimming(&trimming, &self.factory.CreateEllipsisTrimmingSign(&format)?)?;
            }
            format
        };
        self.formats[style as usize] = Some(format.clone());
        Ok(format)
    }
}

fn layout(text: &str, style: Style, w: f32, h: f32) -> Result<IDWriteTextLayout> {
    FONTS.with_borrow_mut(|fonts| {
        let fonts = match fonts {
            Some(fonts) => fonts,
            None => fonts.insert(Fonts::new()?),
        };
        let format = fonts.format(style)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe { fonts.factory.CreateTextLayout(&wide, &format, w, h) }
    })
}

pub fn measure(text: &str, style: Style) -> f32 {
    let mut m = DWRITE_TEXT_METRICS::default();
    layout(text, style, 1e5, 100.0)
        .and_then(|l| unsafe { l.GetMetrics(&mut m) })
        .map_or(0.0, |()| m.widthIncludingTrailingWhitespace)
}

pub fn caret_at(text: &str, style: Style, x: f32) -> usize {
    let Ok(layout) = layout(text, style, 1e5, 100.0) else { return text.len() };
    let (mut trailing, mut inside, mut hit) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
    if unsafe { layout.HitTestPoint(x, 50.0, &mut trailing, &mut inside, &mut hit) }.is_err() {
        return text.len();
    }
    let units = (hit.textPosition + if trailing.as_bool() { hit.length } else { 0 }) as usize;
    let mut seen = 0;
    for (byte, c) in text.char_indices() {
        if seen >= units {
            return byte;
        }
        seen += c.len_utf16();
    }
    text.len()
}

const PIXELS: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

pub fn bgra(w: i32, h: i32) -> BITMAPINFO {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    BITMAPINFO { bmiHeader: header, ..Default::default() }
}

pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    size: (i32, i32),
    target: Option<(ID2D1DeviceContext, ID2D1SolidColorBrush)>,
}

impl Canvas {
    pub fn new(w: i32, h: i32, dpi: f32) -> Result<Self> {
        let mut bits = std::ptr::null_mut();
        let mut canvas = unsafe {
            let bitmap = CreateDIBSection(None, &bgra(w, h), DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            Self { dc, bitmap, old: SelectObject(dc, bitmap.into()), size: (w, h), target: None }
        };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: PIXELS,
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&props)?;
            target.BindDC(canvas.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            let context: ID2D1DeviceContext = target.cast()?;
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            canvas.target = Some((context, brush));
        }
        Ok(canvas)
    }

    pub fn frame(&self, base: Color, draw: impl FnOnce(&Painter)) {
        let Some((context, brush)) = &self.target else { return };
        unsafe {
            context.BeginDraw();
            context.Clear(Some(&color(base)));
            draw(&Painter { context, brush });
            let _ = context.EndDraw(None, None);
        }
    }

    pub fn copy_to(&self, dc: HDC) {
        let _ = unsafe { BitBlt(dc, 0, 0, self.size.0, self.size.1, Some(self.dc), 0, 0, SRCCOPY) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.target = None;
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn color([r, g, b, a]: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub struct Painter<'a> {
    context: &'a ID2D1DeviceContext,
    brush: &'a ID2D1SolidColorBrush,
}

impl Painter<'_> {
    fn ink(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(c)) };
        self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        unsafe {
            self.context.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius },
                self.ink(c),
            )
        };
    }

    pub fn replace(&self, r: Rect, radius: f32, c: Color) {
        unsafe { self.context.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY) };
        self.fill(r, radius, c);
        unsafe { self.context.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER) };
    }

    pub fn edge(&self, r: Rect, radius: f32, c: Color) {
        let rect = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0).d2d();
        unsafe {
            self.context.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect, radiusX: radius - 0.5, radiusY: radius - 0.5 },
                self.ink(c),
                1.0,
                None,
            )
        };
    }

    pub fn text(&self, text: &str, style: Style, r: Rect, c: Color, align: Align) {
        self.draw(text, style, r, c, align, (&[], c));
    }

    pub fn marked(&self, text: &str, style: Style, r: Rect, c: Color, marks: (&[Range<usize>], Color)) {
        self.draw(text, style, r, c, Align::Left, marks);
    }

    fn draw(&self, text: &str, style: Style, r: Rect, c: Color, align: Align, (marks, mark): (&[Range<usize>], Color)) {
        let Ok(layout) = layout(text, style, r.w.max(0.0), r.h) else { return };
        unsafe {
            let _ = layout.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let second =
                if marks.is_empty() { None } else { self.context.CreateSolidColorBrush(&color(mark), None).ok() };
            for m in marks {
                let units = |s: &str| s.encode_utf16().count() as u32;
                let (Some(before), Some(inside)) = (text.get(..m.start), text.get(m.clone())) else { continue };
                let range = DWRITE_TEXT_RANGE { startPosition: units(before), length: units(inside) };
                let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range);
                if let Some(second) = &second {
                    let _ = layout.SetDrawingEffect(second, range);
                }
            }
            self.context.DrawTextLayout(
                Vector2 { X: r.x, Y: r.y },
                &layout,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    pub fn icon(&self, icon: &Icon, r: Rect) {
        let props = D2D1_BITMAP_PROPERTIES { pixelFormat: PIXELS, dpiX: 96.0, dpiY: 96.0 };
        let fit = (r.w / icon.width as f32).min(r.h / icon.height as f32);
        let (w, h) = (icon.width as f32 * fit, icon.height as f32 * fit);
        let to = Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h).d2d();
        unsafe {
            let target: &ID2D1RenderTarget = self.context;
            if let Ok(bitmap) = target.CreateBitmap(
                D2D_SIZE_U { width: icon.width, height: icon.height },
                Some(icon.bgra.as_ptr().cast()),
                icon.width * 4,
                &props,
            ) {
                target.DrawBitmap(&bitmap, Some(&to), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }

    pub fn clip(&self, r: Rect, draw: impl FnOnce()) {
        unsafe {
            self.context.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.context.PopAxisAlignedClip();
        }
    }
}
