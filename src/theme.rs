//! Modern Braun / Teenage Engineering / GMK 9009 tactile matte-beige & wallpaper-tinted
//! frosted glass palettes, critically-damped 144Hz springs (zero overshoot), DPI helpers,
//! and Windows WIC wallpaper accent extractor.

use crate::config::ThemeId;
use windows::core::HSTRING;
use windows::Win32::Foundation::{BOOL, GENERIC_READ, HWND};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1HwndRenderTarget, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_GDI_NATURAL,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetProcessDPIAware, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETDESKWALLPAPER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

const DWMWA_USE_IMMERSIVE_DARK_MODE_ATTR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
const DWMWA_WINDOW_CORNER_PREFERENCE_ATTR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWA_SYSTEMBACKDROP_TYPE_ATTR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
const DWMWCP_ROUND: u32 = 2;
const DWMSBT_NONE: u32 = 1;
const DWMSBT_TRANSIENTWINDOW: u32 = 3;

const fn hex_rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Rgb {
    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    pub fn to_d2d(self, a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let k = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * k,
            g: self.g + (other.g - self.g) * k,
            b: self.b + (other.b - self.b) * k,
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas_bg: D2D1_COLOR_F,
    pub header_bg: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub surface_hover: D2D1_COLOR_F,
    pub recess_well: D2D1_COLOR_F,
    pub recess_border: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_strong: D2D1_COLOR_F,
    pub keycap_face: D2D1_COLOR_F,
    pub keycap_face_hover: D2D1_COLOR_F,
    pub keycap_wall: D2D1_COLOR_F,
    pub keycap_spec: D2D1_COLOR_F,
    pub keycap_active_face: D2D1_COLOR_F,
    pub keycap_active_lip: D2D1_COLOR_F,
    pub keycap_active_ink: D2D1_COLOR_F,
    pub btn_bg: D2D1_COLOR_F,
    pub btn_hover: D2D1_COLOR_F,
    pub accent_primary: D2D1_COLOR_F,
    pub accent_primary_hover: D2D1_COLOR_F,
    pub accent_primary_lip: D2D1_COLOR_F,
    pub ink_on_primary: D2D1_COLOR_F,
    pub accent_green: D2D1_COLOR_F,
    pub accent_green_hover: D2D1_COLOR_F,
    pub accent_green_lip: D2D1_COLOR_F,
    pub accent_red: D2D1_COLOR_F,
    pub accent_red_hover: D2D1_COLOR_F,
    pub accent_red_lip: D2D1_COLOR_F,
    pub accent_red_bg: D2D1_COLOR_F,
    pub accent_amber: D2D1_COLOR_F,
    pub accent_amber_bg: D2D1_COLOR_F,
    pub popover_bg: D2D1_COLOR_F,
    pub ink: D2D1_COLOR_F,
    pub ink_muted: D2D1_COLOR_F,
    pub ink_on_accent: D2D1_COLOR_F,
}

impl Palette {
    pub fn from_theme(theme: ThemeId, glass_mode: bool) -> Self {
        let mut p = match theme {
            ThemeId::Wallpaper => Self::wallpaper(),
            ThemeId::Dark => Self::dark(),
            ThemeId::Light => Self::light(),
            ThemeId::Oled => Self::oled(),
        };

        if glass_mode {
            if p.is_dark {
                p.canvas_bg.a = match theme {
                    ThemeId::Wallpaper => 0.66,
                    ThemeId::Oled => 0.82,
                    _ => 0.72,
                };
                p.header_bg.a = 0.48;
                p.surface = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.065,
                };
                p.border = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.11,
                };
                p.recess_well = D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.28,
                };
            } else {
                p.canvas_bg.a = 0.80;
                p.header_bg.a = 0.62;
                p.surface.a = 0.72;
            }
        } else {
            p.canvas_bg.a = 1.0;
            p.header_bg.a = 1.0;
            p.surface.a = 1.0;
            p.surface_hover.a = 1.0;
            p.recess_well.a = 1.0;
            p.recess_border.a = 1.0;
            p.border.a = 1.0;
            p.border_strong.a = 1.0;
            p.keycap_face.a = 1.0;
            p.keycap_face_hover.a = 1.0;
            p.keycap_wall.a = 1.0;
            p.btn_bg.a = 1.0;
            p.btn_hover.a = 1.0;
            p.popover_bg.a = 1.0;
        }

        p
    }

    pub fn wallpaper() -> Self {
        let (wp_accent, avg_raw) = cached_wallpaper_colors();
        let (h, s, _l) = rgb_to_hsl(wp_accent);
        let accent_rgb = hsl_to_rgb(h, s.clamp(0.36, 0.62), 0.63);
        let accent_hover_rgb = hsl_to_rgb(h, s.clamp(0.36, 0.62), 0.69);
        let accent_lip_rgb = hsl_to_rgb(h, s.clamp(0.34, 0.58), 0.44);

        let base = Rgb::new(0.070, 0.068, 0.065).mix(avg_raw, 0.10);
        let header = Rgb::new(0.052, 0.050, 0.048).mix(avg_raw, 0.08);
        let surface = Rgb::new(0.115, 0.111, 0.106).mix(avg_raw, 0.09);
        let surface_hover = Rgb::new(0.145, 0.140, 0.134).mix(avg_raw, 0.09);
        let recess = Rgb::new(0.048, 0.046, 0.044).mix(avg_raw, 0.07);
        let pop = Rgb::new(0.125, 0.120, 0.115).mix(avg_raw, 0.10);

        let accent = accent_rgb.to_d2d(1.0);
        let accent_lip = accent_lip_rgb.to_d2d(1.0);
        let dark_ink = hex_rgba(0x141210, 1.0);

        Self {
            is_dark: true,
            canvas_bg: base.to_d2d(1.0),
            header_bg: header.to_d2d(1.0),
            surface: surface.to_d2d(1.0),
            surface_hover: surface_hover.to_d2d(1.0),
            recess_well: recess.to_d2d(1.0),
            recess_border: hex_rgba(0x2E2B27, 1.0),
            border: hex_rgba(0x35312D, 1.0),
            border_strong: hex_rgba(0x4B4640, 1.0),
            keycap_face: surface_hover.to_d2d(1.0),
            keycap_face_hover: Rgb::new(0.185, 0.178, 0.170).mix(avg_raw, 0.09).to_d2d(1.0),
            keycap_wall: recess.to_d2d(1.0),
            keycap_spec: hex_rgba(0xFFFFFF, 0.10),
            keycap_active_face: accent,
            keycap_active_lip: accent_lip,
            keycap_active_ink: dark_ink,
            btn_bg: surface_hover.to_d2d(1.0),
            btn_hover: Rgb::new(0.185, 0.178, 0.170).mix(avg_raw, 0.09).to_d2d(1.0),
            accent_primary: accent,
            accent_primary_hover: accent_hover_rgb.to_d2d(1.0),
            accent_primary_lip: accent_lip,
            ink_on_primary: dark_ink,
            accent_green: hex_rgba(0x6E9C69, 1.0),
            accent_green_hover: hex_rgba(0x7CAD76, 1.0),
            accent_green_lip: hex_rgba(0x4D7049, 1.0),
            accent_red: hex_rgba(0xD46A64, 1.0),
            accent_red_hover: hex_rgba(0xE07A74, 1.0),
            accent_red_lip: hex_rgba(0x9E4A45, 1.0),
            accent_red_bg: hex_rgba(0xD46A64, 0.16),
            accent_amber: hex_rgba(0xD49B42, 1.0),
            accent_amber_bg: hex_rgba(0xD49B42, 0.16),
            popover_bg: pop.to_d2d(1.0),
            ink: hex_rgba(0xF2F0EC, 1.0),
            ink_muted: hex_rgba(0xA6A096, 1.0),
            ink_on_accent: dark_ink,
        }
    }

    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            canvas_bg: hex_rgba(0x1A1918, 1.0),
            header_bg: hex_rgba(0x151413, 1.0),
            surface: hex_rgba(0x22201E, 1.0),
            surface_hover: hex_rgba(0x2A2825, 1.0),
            recess_well: hex_rgba(0x141312, 1.0),
            recess_border: hex_rgba(0x2E2B28, 1.0),
            border: hex_rgba(0x322F2B, 1.0),
            border_strong: hex_rgba(0x47433E, 1.0),
            keycap_face: hex_rgba(0x2B2926, 1.0),
            keycap_face_hover: hex_rgba(0x35322E, 1.0),
            keycap_wall: hex_rgba(0x171614, 1.0),
            keycap_spec: hex_rgba(0xFFFFFF, 0.10),
            keycap_active_face: hex_rgba(0xE5B82E, 1.0),
            keycap_active_lip: hex_rgba(0xB38C1B, 1.0),
            keycap_active_ink: hex_rgba(0x141210, 1.0),
            btn_bg: hex_rgba(0x292724, 1.0),
            btn_hover: hex_rgba(0x33302C, 1.0),
            accent_primary: hex_rgba(0xE5B82E, 1.0),
            accent_primary_hover: hex_rgba(0xF0C647, 1.0),
            accent_primary_lip: hex_rgba(0xB38C1B, 1.0),
            ink_on_primary: hex_rgba(0x141210, 1.0),
            accent_green: hex_rgba(0x6E9C69, 1.0),
            accent_green_hover: hex_rgba(0x7CAD76, 1.0),
            accent_green_lip: hex_rgba(0x4D7049, 1.0),
            accent_red: hex_rgba(0xD46A64, 1.0),
            accent_red_hover: hex_rgba(0xE07A74, 1.0),
            accent_red_lip: hex_rgba(0x9E4A45, 1.0),
            accent_red_bg: hex_rgba(0xD46A64, 0.16),
            accent_amber: hex_rgba(0xE5B82E, 1.0),
            accent_amber_bg: hex_rgba(0xE5B82E, 0.16),
            popover_bg: hex_rgba(0x262422, 1.0),
            ink: hex_rgba(0xEDEAE4, 1.0),
            ink_muted: hex_rgba(0x9A948A, 1.0),
            ink_on_accent: hex_rgba(0x141210, 1.0),
        }
    }

    pub const fn light() -> Self {
        Self {
            is_dark: false,
            canvas_bg: hex_rgba(0xF0EDE6, 1.0),
            header_bg: hex_rgba(0xE8E4DC, 1.0),
            surface: hex_rgba(0xFAF8F4, 1.0),
            surface_hover: hex_rgba(0xFFFFFF, 1.0),
            recess_well: hex_rgba(0xE3DFD6, 1.0),
            recess_border: hex_rgba(0xCCC5B7, 1.0),
            border: hex_rgba(0xD4CEC2, 1.0),
            border_strong: hex_rgba(0xB8B0A2, 1.0),
            keycap_face: hex_rgba(0xFAF8F4, 1.0),
            keycap_face_hover: hex_rgba(0xFFFFFF, 1.0),
            keycap_wall: hex_rgba(0xCFC9BC, 1.0),
            keycap_spec: hex_rgba(0xFFFFFF, 0.72),
            keycap_active_face: hex_rgba(0xC99714, 1.0),
            keycap_active_lip: hex_rgba(0x96700B, 1.0),
            keycap_active_ink: hex_rgba(0x1A1918, 1.0),
            btn_bg: hex_rgba(0xE8E4DC, 1.0),
            btn_hover: hex_rgba(0xEFECE5, 1.0),
            accent_primary: hex_rgba(0xC99714, 1.0),
            accent_primary_hover: hex_rgba(0xD8A51D, 1.0),
            accent_primary_lip: hex_rgba(0x96700B, 1.0),
            ink_on_primary: hex_rgba(0x1A1918, 1.0),
            accent_green: hex_rgba(0x5C8558, 1.0),
            accent_green_hover: hex_rgba(0x689464, 1.0),
            accent_green_lip: hex_rgba(0x436440, 1.0),
            accent_red: hex_rgba(0xC25D57, 1.0),
            accent_red_hover: hex_rgba(0xCC6B65, 1.0),
            accent_red_lip: hex_rgba(0x94423D, 1.0),
            accent_red_bg: hex_rgba(0xC25D57, 0.14),
            accent_amber: hex_rgba(0xB3830E, 1.0),
            accent_amber_bg: hex_rgba(0xC99714, 0.15),
            popover_bg: hex_rgba(0xFAF8F4, 1.0),
            ink: hex_rgba(0x1A1918, 1.0),
            ink_muted: hex_rgba(0x5C5850, 1.0),
            ink_on_accent: hex_rgba(0x1A1918, 1.0),
        }
    }

    pub const fn oled() -> Self {
        Self {
            is_dark: true,
            canvas_bg: hex_rgba(0x000000, 1.0),
            header_bg: hex_rgba(0x050505, 1.0),
            surface: hex_rgba(0x0A0A0A, 1.0),
            surface_hover: hex_rgba(0x141414, 1.0),
            recess_well: hex_rgba(0x050505, 1.0),
            recess_border: hex_rgba(0x1F1F1F, 1.0),
            border: hex_rgba(0x1F1F1F, 1.0),
            border_strong: hex_rgba(0x303030, 1.0),
            keycap_face: hex_rgba(0x121212, 1.0),
            keycap_face_hover: hex_rgba(0x1C1C1C, 1.0),
            keycap_wall: hex_rgba(0x000000, 1.0),
            keycap_spec: hex_rgba(0xFFFFFF, 0.08),
            keycap_active_face: hex_rgba(0xF8FAFC, 1.0),
            keycap_active_lip: hex_rgba(0xCBD5E1, 1.0),
            keycap_active_ink: hex_rgba(0x000000, 1.0),
            btn_bg: hex_rgba(0x121212, 1.0),
            btn_hover: hex_rgba(0x1C1C1C, 1.0),
            accent_primary: hex_rgba(0xE5B82E, 1.0),
            accent_primary_hover: hex_rgba(0xF0C647, 1.0),
            accent_primary_lip: hex_rgba(0xB38C1B, 1.0),
            ink_on_primary: hex_rgba(0x0B0B0B, 1.0),
            accent_green: hex_rgba(0x22C55E, 1.0),
            accent_green_hover: hex_rgba(0x4ADE80, 1.0),
            accent_green_lip: hex_rgba(0x15803D, 1.0),
            accent_red: hex_rgba(0xEF4444, 1.0),
            accent_red_hover: hex_rgba(0xF87171, 1.0),
            accent_red_lip: hex_rgba(0xB91C1C, 1.0),
            accent_red_bg: hex_rgba(0xEF4444, 0.16),
            accent_amber: hex_rgba(0xE5B82E, 1.0),
            accent_amber_bg: hex_rgba(0xE5B82E, 0.16),
            popover_bg: hex_rgba(0x0C0C0C, 1.0),
            ink: hex_rgba(0xF8FAFC, 1.0),
            ink_muted: hex_rgba(0x94A3B8, 1.0),
            ink_on_accent: hex_rgba(0x0B0B0B, 1.0),
        }
    }
}

fn get_wallpaper_path() -> Option<String> {
    let mut buf = [0u16; 520];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]);
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

const FALLBACK_WALLPAPER: (Rgb, Rgb) = (Rgb::new(0.84, 0.65, 0.37), Rgb::new(0.18, 0.16, 0.13));

static WALLPAPER_CACHE: std::sync::OnceLock<(Rgb, Rgb)> = std::sync::OnceLock::new();
static WALLPAPER_LOADING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn cached_wallpaper_colors() -> (Rgb, Rgb) {
    WALLPAPER_CACHE.get().copied().unwrap_or(FALLBACK_WALLPAPER)
}

/// Decodes desktop wallpaper colors on a background thread so opening the UI never blocks.
pub fn preload_wallpaper_colors_async(on_ready: impl FnOnce() + Send + 'static) {
    if WALLPAPER_CACHE.get().is_some()
        || WALLPAPER_LOADING.swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("strafe-wallpaper".to_string())
        .spawn(move || {
            let colors = extract_wallpaper_colors().unwrap_or(FALLBACK_WALLPAPER);
            let _ = WALLPAPER_CACHE.set(colors);
            on_ready();
        });
}

/// Samples the current desktop wallpaper down to 64x64 via built-in Windows WIC.
fn extract_wallpaper_colors() -> Option<(Rgb, Rgb)> {
    let path = get_wallpaper_path()?;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let hpath = HSTRING::from(&path);
        let decoder = factory
            .CreateDecoderFromFilename(
                &hpath,
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, 64, 64, WICBitmapInterpolationModeFant)
            .ok()?;
        let conv = factory.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

        let mut pixels = vec![0u8; 64 * 64 * 4];
        conv.CopyPixels(std::ptr::null(), 64 * 4, &mut pixels).ok()?;
        Some(pick_palette_from_rgba(&pixels))
    }
}

/// Quantizes RGBA pixels into 24 hue buckets and selects the strongest tasteful accent + average tint.
pub fn pick_palette_from_rgba(rgba: &[u8]) -> (Rgb, Rgb) {
    let mut avg_r = 0.0f64;
    let mut avg_g = 0.0f64;
    let mut avg_b = 0.0f64;
    let mut count = 0.0f64;

    // 24 hue buckets (15 degrees each) weighted by saturation * mid-lightness.
    let mut buckets = [(0.0f64, 0.0f64, 0.0f64, 0.0f64); 24];

    for px in rgba.chunks_exact(4) {
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;
        avg_r += r as f64;
        avg_g += g as f64;
        avg_b += b as f64;
        count += 1.0;

        let (h, s, l) = rgb_to_hsl(Rgb::new(r, g, b));
        if s > 0.14 && (0.14..=0.84).contains(&l) {
            let mid_weight = 1.0 - (l - 0.48).abs() * 1.4;
            let w = (s as f64).powf(1.35) * (mid_weight.max(0.15) as f64);
            let idx = ((h * 24.0).floor() as usize).min(23);
            buckets[idx].0 += w;
            buckets[idx].1 += r as f64 * w;
            buckets[idx].2 += g as f64 * w;
            buckets[idx].3 += b as f64 * w;
        }
    }

    let avg = if count > 0.0 {
        Rgb::new(
            (avg_r / count) as f32,
            (avg_g / count) as f32,
            (avg_b / count) as f32,
        )
    } else {
        Rgb::new(0.18, 0.16, 0.13)
    };

    let best = buckets
        .iter()
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .copied()
        .unwrap_or((0.0, 0.0, 0.0, 0.0));

    let accent = if best.0 > 0.01 {
        Rgb::new(
            (best.1 / best.0) as f32,
            (best.2 / best.0) as f32,
            (best.3 / best.0) as f32,
        )
    } else {
        // Warm ochre #D4A15C fallback
        Rgb::new(0.84, 0.65, 0.37)
    };

    (accent, avg)
}

pub fn rgb_to_hsl(c: Rgb) -> (f32, f32, f32) {
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - c.r).abs() < 1e-5 {
        (c.g - c.b) / d + if c.g < c.b { 6.0 } else { 0.0 }
    } else if (max - c.g).abs() < 1e-5 {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
    if s < 1e-5 {
        return Rgb::new(l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 0.5 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    };
    Rgb::new(hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

#[inline]
pub fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let k = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

/// Critically-damped spring tuned for 144Hz/240Hz displays: crisp settle, zero overshoot.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    pub fn set_target(&mut self, target: f32, animated: bool) {
        self.target = target;
        if !animated {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    /// Advances the spring by `dt` seconds. Returns `true` if still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.033);
        // Critical damping: damping ≈ 2 * sqrt(520) ≈ 45.6 -> 46.0 (zero overshoot)
        const STIFFNESS: f32 = 520.0;
        const DAMPING: f32 = 46.0;
        let force = (self.target - self.value) * STIFFNESS - self.velocity * DAMPING;
        self.velocity += force * dt;
        self.value += self.velocity * dt;

        if (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.008 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Respects Windows accessibility "Show animations in Windows" setting.
pub fn animations_enabled() -> bool {
    let mut enabled = BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok {
        enabled.as_bool()
    } else {
        true
    }
}

pub fn effective_animations(user_enabled: bool) -> bool {
    user_enabled && animations_enabled()
}

pub unsafe fn apply_window_chrome(hwnd: HWND, theme: ThemeId, glass_mode: bool) {
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

    let dark = match theme {
        ThemeId::Wallpaper | ThemeId::Dark | ThemeId::Oled => BOOL(1),
        ThemeId::Light => BOOL(0),
    };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE_ATTR,
        &dark as *const _ as *const _,
        std::mem::size_of::<BOOL>() as u32,
    );

    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE_ATTR,
        &corner as *const _ as *const _,
        std::mem::size_of::<u32>() as u32,
    );

    let backdrop = if glass_mode {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_SYSTEMBACKDROP_TYPE_ATTR,
        &backdrop as *const _ as *const _,
        std::mem::size_of::<u32>() as u32,
    );
}

#[allow(dead_code)]
pub unsafe fn apply_workstation_chrome(hwnd: HWND) {
    apply_window_chrome(hwnd, ThemeId::Light, false);
}

pub unsafe fn enable_per_monitor_dpi() {
    if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
        let _ = SetProcessDPIAware();
    }
}

pub unsafe fn configure_crisp_rt(
    rt: &ID2D1HwndRenderTarget,
    dwrite: &IDWriteFactory,
    dpi_scale: f32,
) {
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    let mode = if dpi_scale <= 1.25 {
        DWRITE_RENDERING_MODE_GDI_NATURAL
    } else {
        DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC
    };
    if let Ok(params) =
        dwrite.CreateCustomRenderingParams(1.8, 1.0, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, mode)
    {
        rt.SetTextRenderingParams(&params);
    }
}

#[inline]
pub fn snap_px(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

#[inline]
pub fn snap_half_px(v: f32, scale: f32) -> f32 {
    ((v * scale).floor() + 0.5) / scale
}

#[inline]
pub fn crisp_stroke(scale: f32) -> (f32, f32) {
    let px = scale.round().max(1.0);
    let w = px / scale;
    (w, w * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_extracts_warm_accent_from_ochre_pixels() {
        let mut rgba = Vec::new();
        for _ in 0..20 {
            rgba.extend_from_slice(&[205, 152, 72, 255]);
        }
        for _ in 0..40 {
            rgba.extend_from_slice(&[45, 44, 42, 255]);
        }
        let (accent, _avg) = pick_palette_from_rgba(&rgba);
        assert!(accent.r > accent.g && accent.g > accent.b);
    }

    #[test]
    fn rgb_hsl_roundtrip() {
        let orig = Rgb::new(0.84, 0.65, 0.37);
        let (h, s, l) = rgb_to_hsl(orig);
        let back = hsl_to_rgb(h, s, l);
        assert!((orig.r - back.r).abs() < 0.01);
        assert!((orig.g - back.g).abs() < 0.01);
        assert!((orig.b - back.b).abs() < 0.01);
    }
}
