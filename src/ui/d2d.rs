use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{BOOL, PCWSTR, Result, w};
use windows_numerics::Vector2;

// Parallel's arc/foundation.css in sRGB, with arc-ext/tokens.css and index.css overrides.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_strong: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub success_bg: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub track_on: D2D1_COLOR_F,
    pub track_off: D2D1_COLOR_F,
    pub track_hover: D2D1_COLOR_F,
    pub thumb: D2D1_COLOR_F,
    pub thumb_on: D2D1_COLOR_F,
}

impl Theme {
    pub fn for_mode(dark: bool) -> Self {
        let color = |light, night| hex(if dark { night } else { light });
        Self {
            bg: color(0xffffff, 0x121212),
            surface: color(0xffffff, 0x191919),
            hover: color(0xf8f8f8, 0x1f1f1f),
            border: color(0xe9e9e9, 0x2b2b2b),
            border_strong: color(0xc4c4c4, 0x484848),
            text_primary: color(0x0b0b0b, 0xf2f2f2),
            text_secondary: color(0x585858, 0xb4b4b4),
            text_muted: color(0x7d7d7d, 0x8c8c8c),
            success: color(0x00774d, 0x55d69f),
            success_bg: color(0xe8f1ec, 0x232d27),
            danger: color(0xbb2c54, 0xf0738f),
            track_on: color(0x1d1d1d, 0xe8e8e8),
            track_off: color(0xdcdcdc, 0x353535),
            track_hover: color(0xd1d1d1, 0x404040),
            thumb: color(0xffffff, 0xf5f5f5),
            thumb_on: color(0xffffff, 0x141414),
        }
    }

    pub fn dwm_border_rgb(self) -> u32 {
        (self.border.r * 255.0).round() as u32 * 0x010101
    }
}

pub const fn hex(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub const fn with_alpha(mut c: D2D1_COLOR_F, alpha_mul: f32) -> D2D1_COLOR_F {
    c.a *= alpha_mul;
    c
}

#[derive(Debug, Clone, Copy)]
pub struct UiRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl UiRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - 2.0 * dx).max(0.0),
            h: (self.h - 2.0 * dy).max(0.0),
        }
    }
}

pub struct D2DContext {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    body: PCWSTR,
    title: PCWSTR,
}

impl D2DContext {
    pub fn new() -> Result<Self> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        // DirectWrite can accept a missing family and silently substitute a serif font.
        let mut collection = None;
        unsafe { dwrite.GetSystemFontCollection(&mut collection, false)? };
        let choose = |names: &[PCWSTR]| {
            names
                .iter()
                .copied()
                .find(|name| {
                    let mut exists = BOOL::default();
                    let mut index = 0;
                    collection.as_ref().is_some_and(|fonts| unsafe {
                        fonts.FindFamilyName(*name, &mut index, &mut exists).is_ok()
                            && exists.as_bool()
                    })
                })
                .unwrap_or(w!("Segoe UI"))
        };
        let body = choose(&[w!("SF Pro Display"), w!("SF Pro Text"), w!("SF Pro")]);
        let title = choose(&[w!("Inter Variable"), w!("Inter")]);
        Ok(Self {
            d2d,
            dwrite,
            body,
            title,
        })
    }

    pub fn create_hwnd_target(
        &self,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
    ) -> Result<ID2D1HwndRenderTarget> {
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: width_px.max(1),
                height: height_px.max(1),
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let target = unsafe { self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props)? };
        unsafe {
            target.SetDpi(96.0, 96.0);
        }
        Ok(target)
    }

    pub fn text_format(
        &self,
        size_px: f32,
        weight: DWRITE_FONT_WEIGHT,
        h_align: DWRITE_TEXT_ALIGNMENT,
        v_align: DWRITE_PARAGRAPH_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        let family = if weight == WEIGHT_BOLD || weight == WEIGHT_SEMIBOLD {
            self.title
        } else {
            self.body
        };
        unsafe {
            let fmt = self.dwrite.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size_px,
                w!("en-US"),
            )?;
            fmt.SetTextAlignment(h_align)?;
            fmt.SetParagraphAlignment(v_align)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            Ok(fmt)
        }
    }

    pub fn single_line(
        &self,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        let fmt = self.text_format(size, weight, align, DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        unsafe {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            fmt.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &sign,
            )?;
        }
        Ok(fmt)
    }

    pub fn measure(
        &self,
        text: &str,
        fmt: &IDWriteTextFormat,
        width: f32,
    ) -> Result<DWRITE_TEXT_METRICS> {
        let wide: Vec<_> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&wide, fmt, width, 4096.0)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok(metrics)
    }
}

pub const WEIGHT_NORMAL: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_NORMAL;
pub const WEIGHT_MEDIUM: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_MEDIUM;
pub const WEIGHT_SEMIBOLD: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_SEMI_BOLD;
pub const WEIGHT_BOLD: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_BOLD;

pub fn fill_rounded_rect(
    rt: &ID2D1HwndRenderTarget,
    rect: UiRect,
    radius: f32,
    color: D2D1_COLOR_F,
) {
    unsafe {
        if let Ok(brush) = rt.CreateSolidColorBrush(&color, None) {
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            rt.FillRoundedRectangle(&rr, &brush);
        }
    }
}

pub fn stroke_rounded_rect(
    rt: &ID2D1HwndRenderTarget,
    rect: UiRect,
    radius: f32,
    width: f32,
    color: D2D1_COLOR_F,
) {
    unsafe {
        if let Ok(brush) = rt.CreateSolidColorBrush(&color, None) {
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            rt.DrawRoundedRectangle(&rr, &brush, width, None);
        }
    }
}

pub fn fill_circle(rt: &ID2D1HwndRenderTarget, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F) {
    unsafe {
        if let Ok(brush) = rt.CreateSolidColorBrush(&color, None) {
            let ellipse = D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: r,
                radiusY: r,
            };
            rt.FillEllipse(&ellipse, &brush);
        }
    }
}

pub fn draw_line(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    color: D2D1_COLOR_F,
) {
    unsafe {
        if let Ok(brush) = rt.CreateSolidColorBrush(&color, None) {
            rt.DrawLine(
                Vector2 { X: x0, Y: y0 },
                Vector2 { X: x1, Y: y1 },
                &brush,
                width,
                None,
            );
        }
    }
}

pub fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: UiRect,
    color: D2D1_COLOR_F,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        if let Ok(brush) = rt.CreateSolidColorBrush(&color, None) {
            rt.DrawText(
                &wide,
                fmt,
                &rect.to_d2d(),
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

pub fn draw_toggle_switch(
    rt: &ID2D1HwndRenderTarget,
    rect: UiRect,
    on: bool,
    hovered: bool,
    enabled: bool,
    theme: Theme,
) {
    let r = rect.h * 0.5;
    let track = if on {
        theme.track_on
    } else if hovered {
        theme.track_hover
    } else {
        theme.track_off
    };
    let opacity = if enabled { 1.0 } else { 0.5 };
    fill_rounded_rect(rt, rect, r, with_alpha(track, opacity));
    let cx = if on { rect.x + rect.w - r } else { rect.x + r };
    let cy = rect.y + r;
    let thumb = if on { theme.thumb_on } else { theme.thumb };
    fill_circle(
        rt,
        cx,
        cy + 0.75,
        r - 2.5,
        rgba(0.0, 0.0, 0.0, 0.15 * opacity),
    );
    fill_circle(rt, cx, cy, r - 3.0, with_alpha(thumb, opacity));
}
