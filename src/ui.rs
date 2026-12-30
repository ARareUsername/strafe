//! Left Sidebar App Shell UI — Pure Win32 + Direct2D + DirectWrite.
//! Supports 3 live themes (Dark Dolch, 9009 Beige, Swiss Dark), UI Scale (90–125%),
//! critically-damped 144Hz `DwmFlush()` springs, Dynamic Live Keycap Stage, and tooltips.

use crate::config::{
    AppConfig, KeyMapping, Profile, SmartTypingConfig, SocdMode, ThemeId,
};
use crate::safety::{check_game_safety, SafetyLevel};
use crate::scancode::{
    scancode_name, SC_A, SC_D, SC_DOWN, SC_LEFT, SC_RIGHT, SC_S, SC_UP, SC_W,
};
use crate::theme::{
    apply_window_chrome, configure_crisp_rt, crisp_stroke, effective_animations, lerp_color,
    snap_half_px, snap_px, Palette, Spring,
};
use crate::tray::TrayHandle;
use crate::win32_hook::{
    browse_exe_dialog, list_running_exes, mask_has_key, set_start_with_windows, HookRuntime,
};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_GDI_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    GetDC, GetDeviceCaps, InvalidateRect, ReleaseDC, ValidateRect, LOGPIXELSX,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, IsZoomed, LoadCursorW, PostMessageW, RegisterClassW,
    SetCursor, SetWindowLongPtrW, ShowWindow, CS_DBLCLKS, GWLP_USERDATA, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW,
    IDC_HAND, MINMAXINFO, SIZE_MINIMIZED, SM_CXSCREEN, SM_CYSCREEN, SW_MAXIMIZE, SW_RESTORE,
    SW_SHOW, WM_APP, WM_CLOSE, WM_DESTROY, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_PAINT, WM_SETCURSOR,
    WM_SIZE, WNDCLASSW, WS_EX_APPWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_VISIBLE,
};

pub const WM_APP_SYNC: u32 = WM_APP + 101;
const WM_APP_ANIM: u32 = WM_APP + 102;
const WM_APP_THEME_READY: u32 = WM_APP + 103;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const UI_CLASS_NAME: PCWSTR = w!("StrafeWorkstationWindow");

const DEFAULT_WIN_W: f32 = 960.0;
const DEFAULT_WIN_H: f32 = 660.0;
const MIN_WIN_W: f32 = 820.0;
const MIN_WIN_H: f32 = 580.0;
const SIDEBAR_W: f32 = 216.0;
const MAIN_PAD_X: f32 = 28.0;
#[allow(dead_code)]
const MAIN_PAD_Y: f32 = 22.0;

const UI_FONTS: [&str; 4] = [
    "Segoe UI",
    "Bahnschrift",
    "JetBrainsMono Nerd Font",
    "Cascadia Mono",
];

const TIP_TYPING: &str = "Pauses SOCD on Backspace, chat keys (Enter/T/Y), or rapid typing bursts so overlapping letters never double-trigger. Resumes on Enter, Esc, or holding a movement key for 200ms.";
const TIP_RIGHT_HAND: &str = "Pauses SOCD as soon as you press right-hand keys (Y–P, H–L, N–M, Backspace) when your hand leaves the mouse. Turn off for keyboard-only games like Tekken.";
const TIP_DUP_KEY: &str = "Duplicate key: also used in another pair";

pub struct SharedAppState {
    pub cfg: AppConfig,
    pub selected_profile: usize,
    pub capturing_row: Option<usize>,
    pub capturing_slot: usize, // 0 = key_a, 1 = key_b
    pub capturing_hotkey: bool,
    #[allow(dead_code)]
    pub status_toast: String,
    pub hook: Option<Arc<HookRuntime>>,
    pub tray: Option<TrayHandle>,
    #[allow(dead_code)]
    pub on_quit: Option<Box<dyn Fn() + Send + Sync>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainView {
    Profile,
    AddGame,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
struct Rect {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

impl Rect {
    const fn new(l: f32, t: f32, r: f32, b: f32) -> Self {
        Self { l, t, r, b }
    }
    fn w(self) -> f32 {
        self.r - self.l
    }
    fn h(self) -> f32 {
        self.b - self.t
    }
    fn cx(self) -> f32 {
        (self.l + self.r) * 0.5
    }
    fn cy(self) -> f32 {
        (self.t + self.b) * 0.5
    }
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.l && x <= self.r && y >= self.t && y <= self.b
    }
    fn offset_y(self, dy: f32) -> Self {
        Self::new(self.l, self.t + dy, self.r, self.b + dy)
    }
    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.l,
            top: self.t,
            right: self.r,
            bottom: self.b,
        }
    }
    fn rr(self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.d2d(),
            radiusX: radius,
            radiusY: radius,
        }
    }
    fn rr_stroke(self, radius: f32, scale: f32) -> (D2D1_ROUNDED_RECT, f32) {
        let (w, inset) = crisp_stroke(scale);
        let r = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: snap_px(self.l, scale) + inset,
                top: snap_px(self.t, scale) + inset,
                right: snap_px(self.r, scale) - inset,
                bottom: snap_px(self.b, scale) - inset,
            },
            radiusX: (radius - inset).max(0.0),
            radiusY: (radius - inset).max(0.0),
        };
        (r, w)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BtnStyle {
    Keycap,
    Secondary,
    Primary,
    Danger,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum HitId {
    // Window controls
    MinBtn,
    MaxBtn,
    CloseBtn,
    // Sidebar
    SidebarProfile(usize),
    SidebarWarn(usize),
    AddGameBtn,
    MasterToggle,
    SettingsBtn,
    // Profile view
    ProfileToggle,
    ResetProfileBtn,
    DeleteProfileBtn,
    PresetWasd,
    PresetArrows,
    PresetPair,
    KeyA(usize),
    SwapMapping(usize),
    KeyB(usize),
    ModeDrop(usize),
    DupWarn(usize),
    RemoveMapping(usize),
    SmartTypingToggle,
    RightHandToggle,
    InfoTyping,
    InfoRightHand,
    // Add game view
    CancelAddGameBtn,
    RefreshAppsBtn,
    BrowseExeBtn,
    RunningAppRow(usize),
    // Settings view
    ThemeCard(usize),
    GlassToggle,
    ScaleSlider,
    FontDrop,
    AnimationsToggle,
    StartupToggle,
    HotkeyBtn,
    HotkeyClearBtn,
    AudioCueToggle,
    AutoPauseToggle,
    OpenConfigBtn,
    // Popover
    PopoverItem(usize),
    FontPopoverItem(usize),
}

struct HitItem {
    id: HitId,
    rect: Rect,
    cursor_hand: bool,
    tooltip: Option<String>,
}

#[derive(Clone)]
enum PopoverKind {
    Mode(usize),
    Font,
}

#[derive(Clone)]
struct PopoverState {
    kind: PopoverKind,
    anchor: Rect,
}

struct AnimSignal {
    state: Mutex<(bool, bool)>, // (active, stopped)
    cv: Condvar,
}

impl AnimSignal {
    fn new() -> Self {
        Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        }
    }
    fn set_active(&self, on: bool) {
        if let Ok(mut g) = self.state.lock() {
            g.0 = on;
            if on {
                self.cv.notify_one();
            }
        }
    }
    fn stop(&self) {
        if let Ok(mut g) = self.state.lock() {
            g.0 = false;
            g.1 = true;
            self.cv.notify_all();
        }
    }
}

struct Fonts {
    brand: IDWriteTextFormat,
    section: IDWriteTextFormat,
    title: IDWriteTextFormat,
    headline: IDWriteTextFormat,
    #[allow(dead_code)]
    body: IDWriteTextFormat,
    body_med: IDWriteTextFormat,
    sidebar_item: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_muted: IDWriteTextFormat,
    mono: IDWriteTextFormat,
    keycap: IDWriteTextFormat,
    keycap_sm: IDWriteTextFormat,
    center_med: IDWriteTextFormat,
    center_sm: IDWriteTextFormat,
    right_sm: IDWriteTextFormat,
}

fn mk_fmt(
    dw: &IDWriteFactory,
    family: PCWSTR,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    halign: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    valign: windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT,
    wrap: windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING,
) -> IDWriteTextFormat {
    unsafe {
        let fmt = dw
            .CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
            .expect("CreateTextFormat");
        let _ = fmt.SetTextAlignment(halign);
        let _ = fmt.SetParagraphAlignment(valign);
        let _ = fmt.SetWordWrapping(wrap);
        fmt
    }
}

impl Fonts {
    fn new(dw: &IDWriteFactory, ui_font_name: &str) -> Self {
        let ui_h = HSTRING::from(ui_font_name);
        let ui = PCWSTR(ui_h.as_ptr());
        let brand_font = w!("Bahnschrift");
        let mono = w!("Cascadia Mono");
        let sidebar_item = mk_fmt(
            dw,
            ui,
            13.0,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            DWRITE_WORD_WRAPPING_NO_WRAP,
        );
        unsafe {
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = dw.CreateEllipsisTrimmingSign(&sidebar_item) {
                let _ = sidebar_item.SetTrimming(&trim, &ellipsis);
            }
        }
        Self {
            brand: mk_fmt(
                dw,
                brand_font,
                17.5,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            section: mk_fmt(
                dw,
                ui,
                10.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            title: mk_fmt(
                dw,
                ui,
                21.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            headline: mk_fmt(
                dw,
                ui,
                14.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            body: mk_fmt(
                dw,
                ui,
                13.0,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            body_med: mk_fmt(
                dw,
                ui,
                13.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            sidebar_item,
            small: mk_fmt(
                dw,
                ui,
                11.5,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                DWRITE_WORD_WRAPPING_WRAP,
            ),
            small_muted: mk_fmt(
                dw,
                ui,
                11.5,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            mono: mk_fmt(
                dw,
                mono,
                11.5,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            keycap: mk_fmt(
                dw,
                ui,
                13.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            keycap_sm: mk_fmt(
                dw,
                ui,
                10.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            center_med: mk_fmt(
                dw,
                ui,
                12.5,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            center_sm: mk_fmt(
                dw,
                ui,
                11.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
            right_sm: mk_fmt(
                dw,
                ui,
                11.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            ),
        }
    }
}

struct WindowState {
    hwnd: HWND,
    shared: Arc<Mutex<SharedAppState>>,
    on_close: Option<Box<dyn Fn() + Send + Sync>>,
    _d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fonts: Fonts,
    pal: Palette,
    dpi_scale: f32,
    ui_scale_pct: u16,
    win_w: f32,
    win_h: f32,
    view: MainView,
    scroll_y: f32,
    max_scroll: f32,
    hover: Option<HitId>,
    pressed: Option<HitId>,
    mouse_x: f32,
    mouse_y: f32,
    tracking_mouse: bool,
    popover: Option<PopoverState>,
    running_apps: Vec<String>,
    hits: Vec<HitItem>,
    popover_hits: Vec<HitItem>,
    dragging_scale: bool,
    scale_track_rect: Rect,
    // Animation state
    anim_signal: Arc<AnimSignal>,
    last_frame: Instant,
    hover_springs: HashMap<HitId, Spring>,
    switch_springs: HashMap<HitId, Spring>,
    key_springs: HashMap<u16, Spring>,
}

impl WindowState {
    fn eff_scale(&self) -> f32 {
        (self.dpi_scale * (self.ui_scale_pct as f32 / 100.0)).max(0.5)
    }

    fn apply_scale(&mut self) {
        let eff = self.eff_scale();
        if let Some(rt) = &self.rt {
            unsafe {
                let dpi = eff * 96.0;
                rt.SetDpi(dpi, dpi);
                configure_crisp_rt(rt, &self.dwrite, eff);
            }
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let px_w = (rc.right - rc.left).max(1) as f32;
        let px_h = (rc.bottom - rc.top).max(1) as f32;
        self.win_w = px_w / eff;
        self.win_h = px_h / eff;
    }

    fn ensure_rt(&mut self) -> bool {
        if self.rt.is_some() {
            return true;
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;
        let eff = self.eff_scale();
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: eff * 96.0,
            dpiY: eff * 96.0,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: self.hwnd,
            pixelSize: D2D_SIZE_U { width: w, height: h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = unsafe { self._d2d.CreateHwndRenderTarget(&props, &hwnd_props) };
        let Ok(rt) = rt else {
            return false;
        };
        unsafe {
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            configure_crisp_rt(&rt, &self.dwrite, eff);
        }
        let brush = unsafe { rt.CreateSolidColorBrush(&self.pal.ink, None) }.ok();
        self.rt = Some(rt);
        self.brush = brush;
        self.win_w = w as f32 / eff;
        self.win_h = h as f32 / eff;
        true
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn kick_anim(&mut self) {
        self.last_frame = Instant::now();
        self.anim_signal.set_active(true);
    }

    fn set_hover_target(&mut self, id: &HitId, hovered: bool, animated: bool) {
        let s = self
            .hover_springs
            .entry(id.clone())
            .or_insert_with(|| Spring::new(if hovered { 1.0 } else { 0.0 }));
        s.set_target(if hovered { 1.0 } else { 0.0 }, animated);
    }

    fn hover_val(&self, id: &HitId) -> f32 {
        self.hover_springs.get(id).map(|s| s.value).unwrap_or(0.0)
    }

    fn switch_val(&mut self, id: HitId, on: bool, animated: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        let s = self
            .switch_springs
            .entry(id)
            .or_insert_with(|| Spring::new(target));
        if (s.target - target).abs() > 0.001 {
            s.set_target(target, animated);
            if animated {
                self.anim_signal.set_active(true);
            }
        }
        s.value
    }

    fn key_val(&mut self, sc: u16, active: bool, animated: bool) -> f32 {
        let target = if active { 1.0 } else { 0.0 };
        let s = self
            .key_springs
            .entry(sc)
            .or_insert_with(|| Spring::new(target));
        if (s.target - target).abs() > 0.001 {
            s.set_target(target, animated);
            if animated {
                self.anim_signal.set_active(true);
            }
        }
        s.value
    }

    fn step_animations(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        let mut moving = false;
        for s in self.hover_springs.values_mut() {
            if s.step(dt) {
                moving = true;
            }
        }
        for s in self.switch_springs.values_mut() {
            if s.step(dt) {
                moving = true;
            }
        }
        for s in self.key_springs.values_mut() {
            if s.step(dt) {
                moving = true;
            }
        }
        self.anim_signal.set_active(moving);
        self.invalidate();
    }

    fn draw_fill_rr(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, r: Rect, rad: f32, col: D2D1_COLOR_F) {
        unsafe {
            b.SetColor(&col);
            rt.FillRoundedRectangle(&r.rr(rad), b);
        }
    }

    fn draw_stroke_rr(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        r: Rect,
        rad: f32,
        col: D2D1_COLOR_F,
    ) {
        let (rr, w) = r.rr_stroke(rad, self.eff_scale());
        unsafe {
            b.SetColor(&col);
            rt.DrawRoundedRectangle(&rr, b, w, None);
        }
    }

    fn draw_fill_rect(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, r: Rect, col: D2D1_COLOR_F) {
        unsafe {
            b.SetColor(&col);
            rt.FillRectangle(&r.d2d(), b);
        }
    }

    fn measure_text_w(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        let h: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&h, fmt, 1000.0, 40.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace.ceil();
                }
            }
        }
        text.len() as f32 * 7.5
    }

    fn draw_text(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        text: &str,
        fmt: &IDWriteTextFormat,
        r: Rect,
        col: D2D1_COLOR_F,
    ) {
        let h: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            b.SetColor(&col);
            rt.DrawText(&h, fmt, &r.d2d(), b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_GDI_NATURAL);
        }
    }

    fn draw_button(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        id: HitId,
        rect: Rect,
        label: &str,
        style: BtnStyle,
        fmt: IDWriteTextFormat,
        tooltip: Option<&str>,
    ) {
        let pal = self.pal;
        let hv = self.hover_val(&id);
        let pressed = self.pressed.as_ref() == Some(&id);
        let dy = if pressed { 1.0 } else { 0.0 };
        let draw_r = rect.offset_y(dy);

        match style {
            BtnStyle::Primary => {
                let lip = pal.accent_primary_lip;
                let bg = lerp_color(pal.accent_primary, pal.accent_primary_hover, hv);
                if !pressed {
                    self.draw_fill_rr(rt, b, rect.offset_y(1.5), 6.0, lip);
                }
                self.draw_fill_rr(rt, b, draw_r, 6.0, bg);
                self.draw_text(rt, b, label, &fmt, draw_r, pal.ink_on_primary);
            }
            BtnStyle::Danger => {
                let bg = lerp_color(pal.btn_bg, pal.accent_red_bg, hv);
                let brd = lerp_color(pal.border, pal.accent_red, hv);
                let fg = lerp_color(pal.ink_muted, pal.accent_red, hv);
                self.draw_fill_rr(rt, b, draw_r, 6.0, bg);
                self.draw_stroke_rr(rt, b, draw_r, 6.0, brd);
                self.draw_text(rt, b, label, &fmt, draw_r, fg);
            }
            BtnStyle::Keycap => {
                let bg = lerp_color(pal.keycap_face, pal.keycap_face_hover, hv);
                let brd = lerp_color(pal.border_strong, pal.accent_primary, hv * 0.65);
                if !pressed {
                    self.draw_fill_rr(rt, b, rect.offset_y(2.0), 6.0, pal.keycap_wall);
                }
                self.draw_fill_rr(rt, b, draw_r, 6.0, bg);
                self.draw_stroke_rr(rt, b, draw_r, 6.0, brd);
                self.draw_text(rt, b, label, &fmt, draw_r, pal.ink);
            }
            BtnStyle::Secondary => {
                let bg = lerp_color(pal.btn_bg, pal.btn_hover, hv);
                let brd = lerp_color(pal.border, pal.border_strong, hv);
                self.draw_fill_rr(rt, b, draw_r, 6.0, bg);
                self.draw_stroke_rr(rt, b, draw_r, 6.0, brd);
                self.draw_text(rt, b, label, &fmt, draw_r, pal.ink);
            }
        }

        self.hits.push(HitItem {
            id,
            rect,
            cursor_hand: true,
            tooltip: tooltip.map(|s| s.to_string()),
        });
    }

    fn draw_switch(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        id: HitId,
        rect: Rect,
        on: bool,
        animated: bool,
    ) {
        let t = self.switch_val(id.clone(), on, animated);
        let pal = self.pal;
        let track_bg = lerp_color(pal.recess_well, pal.accent_primary, t);
        let track_brd = lerp_color(pal.recess_border, pal.accent_primary_lip, t);
        self.draw_fill_rr(rt, b, rect, 6.0, track_bg);
        self.draw_stroke_rr(rt, b, rect, 6.0, track_brd);

        let pad = 3.0;
        let thumb_w = rect.h() - pad * 2.0;
        let travel = (rect.w() - pad * 2.0 - thumb_w).max(0.0);
        let thumb_l = rect.l + pad + travel * t;
        let thumb = Rect::new(thumb_l, rect.t + pad, thumb_l + thumb_w, rect.b - pad);
        let thumb_col = lerp_color(pal.ink_muted, pal.ink_on_primary, t);
        self.draw_fill_rr(rt, b, thumb, 4.0, thumb_col);

        self.hits.push(HitItem {
            id,
            rect,
            cursor_hand: true,
            tooltip: None,
        });
    }

    fn draw_warn_badge(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        id: HitId,
        rect: Rect,
        is_red: bool,
        tooltip: &str,
    ) {
        let pal = self.pal;
        let fg = if is_red { pal.accent_red } else { pal.accent_amber };
        let bg = if is_red { pal.accent_red_bg } else { pal.accent_amber_bg };
        self.draw_fill_rr(rt, b, rect, 4.0, bg);
        self.draw_stroke_rr(rt, b, rect, 4.0, fg);
        self.draw_text(rt, b, "!", &self.fonts.center_sm, rect, fg);
        self.hits.push(HitItem {
            id,
            rect,
            cursor_hand: true,
            tooltip: Some(tooltip.to_string()),
        });
    }

    fn draw_info_badge(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        id: HitId,
        rect: Rect,
        tooltip: &str,
    ) {
        let pal = self.pal;
        let hv = self.hover_val(&id);
        let fg = lerp_color(pal.ink_muted, pal.ink, hv);
        let brd = lerp_color(pal.border_strong, pal.accent_primary, hv);
        self.draw_stroke_rr(rt, b, rect, 4.0, brd);
        self.draw_text(rt, b, "i", &self.fonts.center_sm, rect, fg);
        self.hits.push(HitItem {
            id,
            rect,
            cursor_hand: false,
            tooltip: Some(tooltip.to_string()),
        });
    }

    fn draw_keycap_tile(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        sc: u16,
        rect: Rect,
        phys_on: bool,
        out_on: bool,
        animated: bool,
    ) {
        let pal = self.pal;
        let press_t = self.key_val(sc, phys_on || out_on, animated);
        let cancelled = phys_on && !out_on;
        let dy = press_t * 2.0;
        let face_r = rect.offset_y(dy);

        if press_t < 0.95 {
            self.draw_fill_rr(rt, b, rect.offset_y(3.0), 6.0, pal.keycap_wall);
        }

        let (face_bg, brd, ink) = if cancelled {
            (pal.accent_red, pal.accent_red_lip, pal.ink_on_accent)
        } else if out_on {
            (
                pal.keycap_active_face,
                pal.keycap_active_lip,
                pal.keycap_active_ink,
            )
        } else if phys_on {
            (pal.keycap_face_hover, pal.accent_primary, pal.ink)
        } else {
            (pal.keycap_face, pal.border_strong, pal.ink)
        };

        self.draw_fill_rr(rt, b, face_r, 6.0, face_bg);
        self.draw_stroke_rr(rt, b, face_r, 6.0, brd);

        let name = short_key_label(sc);
        let fmt = if name.len() > 2 {
            &self.fonts.keycap_sm
        } else {
            &self.fonts.keycap
        };
        self.draw_text(rt, b, &name, fmt, face_r, ink);
    }

    fn draw_brand_logo(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        x: f32,
        cy: f32,
        enabled: bool,
    ) {
        let pal = self.pal;
        let cx = x + 10.0;
        let s = 7.5;
        let t = 3.0;
        let gap = 1.5;

        let draw_chevron = |pts: [D2D_POINT_2F; 6], col: D2D1_COLOR_F| unsafe {
            if let Ok(geo) = self._d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&pts[1..]);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    b.SetColor(&col);
                    rt.FillGeometry(&geo, b, None);
                }
            }
        };

        // Left chevron (<)
        draw_chevron(
            [
                D2D_POINT_2F { x: cx - gap, y: cy - s },
                D2D_POINT_2F { x: cx - gap - s, y: cy },
                D2D_POINT_2F { x: cx - gap, y: cy + s },
                D2D_POINT_2F { x: cx - gap, y: cy + s - t },
                D2D_POINT_2F { x: cx - gap - s + t, y: cy },
                D2D_POINT_2F { x: cx - gap, y: cy - s + t },
            ],
            pal.ink_muted,
        );

        // Right chevron (>) — matches active theme/wallpaper accent when ON
        draw_chevron(
            [
                D2D_POINT_2F { x: cx + gap, y: cy - s },
                D2D_POINT_2F { x: cx + gap + s, y: cy },
                D2D_POINT_2F { x: cx + gap, y: cy + s },
                D2D_POINT_2F { x: cx + gap, y: cy + s - t },
                D2D_POINT_2F { x: cx + gap + s - t, y: cy },
                D2D_POINT_2F { x: cx + gap, y: cy - s + t },
            ],
            if enabled { pal.accent_primary } else { pal.ink_muted },
        );

        // Bold wide-tracked Bahnschrift wordmark
        let text_col = if enabled { pal.ink } else { pal.ink_muted };
        let mut cur_x = x + 28.0;
        let tracking = 2.4;
        for ch in ["S", "T", "R", "A", "F", "E"] {
            let cw = self.measure_text_w(ch, &self.fonts.brand);
            self.draw_text(
                rt,
                b,
                ch,
                &self.fonts.brand,
                Rect::new(cur_x, cy - 13.0, cur_x + cw + 4.0, cy + 13.0),
                text_col,
            );
            cur_x += cw + tracking;
        }
    }

    fn draw_cog_icon(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        col: D2D1_COLOR_F,
    ) {
        let teeth = 8;
        let outer_r = 8.2;
        let inner_r = 5.4;
        let stroke = 1.6;
        unsafe {
            b.SetColor(&col);
            for i in 0..teeth {
                let ang = (i as f32) * std::f32::consts::TAU / (teeth as f32);
                let (s, c) = ang.sin_cos();
                let p0 = D2D_POINT_2F {
                    x: cx + c * inner_r,
                    y: cy + s * inner_r,
                };
                let p1 = D2D_POINT_2F {
                    x: cx + c * outer_r,
                    y: cy + s * outer_r,
                };
                rt.DrawLine(p0, p1, b, stroke, None);
            }
            let ring = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 5.5,
                radiusY: 5.5,
            };
            rt.DrawEllipse(&ring, b, stroke, None);
            let hole = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 2.3,
                radiusY: 2.3,
            };
            rt.DrawEllipse(&hole, b, 1.4, None);
        }
    }

    fn draw_window_controls(&mut self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, win_w: f32) {
        let pal = self.pal;
        let bw = 34.0;
        let bh = 26.0;
        let top = 8.0;
        let close_r = Rect::new(win_w - 8.0 - bw, top, win_w - 8.0, top + bh);
        let max_r = Rect::new(close_r.l - 2.0 - bw, top, close_r.l - 2.0, top + bh);
        let min_r = Rect::new(max_r.l - 2.0 - bw, top, max_r.l - 2.0, top + bh);

        let items = [
            (HitId::MinBtn, min_r, "—", false),
            (HitId::MaxBtn, max_r, "□", false),
            (HitId::CloseBtn, close_r, "×", true),
        ];
        for (id, rect, glyph, is_close) in items {
            let hv = self.hover_val(&id);
            if hv > 0.01 {
                let bg = if is_close {
                    lerp_color(pal.canvas_bg, pal.accent_red, hv)
                } else {
                    lerp_color(pal.canvas_bg, pal.surface_hover, hv)
                };
                self.draw_fill_rr(rt, b, rect, 5.0, bg);
            }
            let fg = if is_close && hv > 0.25 {
                pal.ink_on_accent
            } else {
                lerp_color(pal.ink_muted, pal.ink, hv)
            };
            self.draw_text(rt, b, glyph, &self.fonts.center_med, rect, fg);
            self.hits.push(HitItem {
                id,
                rect,
                cursor_hand: true,
                tooltip: None,
            });
        }
    }

    fn set_scale_from_x(&mut self, x: f32) {
        let t = self.scale_track_rect;
        if t.w() <= 1.0 {
            return;
        }
        let frac = ((x - t.l) / t.w()).clamp(0.0, 1.0);
        let raw = 85.0 + frac * 45.0;
        let stepped = ((raw / 5.0).round() * 5.0).clamp(85.0, 130.0) as u16;
        if stepped != self.ui_scale_pct {
            self.ui_scale_pct = stepped;
            if let Ok(mut s) = self.shared.lock() {
                s.cfg.ui_scale = stepped;
                let _ = s.cfg.save();
            }
            self.apply_scale();
            self.invalidate();
        }
    }
    fn render(&mut self) {
        if !self.ensure_rt() {
            return;
        }
        let Some(rt) = self.rt.clone() else {
            return;
        };
        let Some(brush) = self.brush.clone() else {
            return;
        };

        let (
            cfg,
            selected_profile,
            capturing_row,
            capturing_slot,
            capturing_hotkey,
            phys_mask,
            out_mask,
            ext_phys_mask,
            ext_out_mask,
            auto_paused,
            typing_active,
        ) = {
            let Ok(s) = self.shared.lock() else {
                return;
            };
            let (pm, om, epm, eom, ap, ta) = if let Some(hk) = &s.hook {
                let (pm, om, epm, eom) = hk.live_masks_snapshot();
                (
                    pm,
                    om,
                    epm,
                    eom,
                    hk.auto_paused.load(Ordering::Acquire),
                    hk.typing_active.load(Ordering::Acquire),
                )
            } else {
                ([0, 0], [0, 0], [0, 0], [0, 0], false, false)
            };
            (
                s.cfg.clone(),
                s.selected_profile.min(s.cfg.profiles.len().saturating_sub(1)),
                s.capturing_row,
                s.capturing_slot,
                s.capturing_hotkey,
                pm,
                om,
                epm,
                eom,
                ap,
                ta,
            )
        };

        let animated = effective_animations(cfg.animations);
        self.hits.clear();
        self.popover_hits.clear();
        let pal = self.pal;
        let win_w = self.win_w;
        let win_h = self.win_h;
        let eff = self.eff_scale();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.canvas_bg));
        }

        // ---- LEFT SIDEBAR ----
        let sb_rect = Rect::new(0.0, 0.0, SIDEBAR_W, win_h);
        self.draw_fill_rect(&rt, &brush, sb_rect, pal.header_bg);
        let div_x = snap_half_px(SIDEBAR_W, eff);
        unsafe {
            brush.SetColor(&pal.border);
            rt.DrawLine(
                D2D_POINT_2F { x: div_x, y: 0.0 },
                D2D_POINT_2F { x: div_x, y: win_h },
                &brush,
                1.0 / eff,
                None,
            );
        }

        // Brand header: Opposing Chevrons + bold tracked Bahnschrift STRAFE + Master toggle
        self.draw_brand_logo(&rt, &brush, 16.0, 25.0, cfg.global_enabled);
        self.draw_switch(
            &rt,
            &brush,
            HitId::MasterToggle,
            Rect::new(SIDEBAR_W - 56.0, 14.0, SIDEBAR_W - 14.0, 36.0),
            cfg.global_enabled,
            animated,
        );

        // PROFILES label
        self.draw_text(
            &rt,
            &brush,
            "PROFILES",
            &self.fonts.section,
            Rect::new(18.0, 52.0, SIDEBAR_W - 18.0, 72.0),
            pal.ink_muted,
        );

        let footer_h = 56.0;
        let mut sy = 76.0;
        let profile_max_y = win_h - footer_h - 46.0;

        for (idx, p) in cfg.profiles.iter().enumerate() {
            if sy + 34.0 > profile_max_y {
                break;
            }
            let row_r = Rect::new(10.0, sy, SIDEBAR_W - 10.0, sy + 32.0);
            let is_active = self.view == MainView::Profile && selected_profile == idx;
            let id = HitId::SidebarProfile(idx);
            let hv = self.hover_val(&id);

            let bg = if is_active {
                pal.surface
            } else {
                lerp_color(pal.header_bg, pal.surface_hover, hv)
            };
            self.draw_fill_rr(&rt, &brush, row_r, 6.0, bg);
            if is_active {
                let bar = Rect::new(row_r.l, row_r.t + 6.0, row_r.l + 3.0, row_r.b - 6.0);
                self.draw_fill_rr(&rt, &brush, bar, 2.0, pal.accent_primary);
            }

            let warn = p.exe.as_deref().and_then(check_game_safety);
            let text_r = if warn.is_some() {
                Rect::new(row_r.l + 12.0, row_r.t, row_r.r - 30.0, row_r.b)
            } else {
                Rect::new(row_r.l + 12.0, row_r.t, row_r.r - 10.0, row_r.b)
            };
            let text_col = if is_active { pal.ink } else { pal.ink_muted };
            let disp_name = p.display_name();
            self.draw_text(
                &rt,
                &brush,
                &disp_name,
                &self.fonts.sidebar_item,
                text_r,
                text_col,
            );

            self.hits.push(HitItem {
                id,
                rect: row_r,
                cursor_hand: true,
                tooltip: None,
            });

            if let Some(w) = warn {
                let badge_r = Rect::new(row_r.r - 24.0, row_r.cy() - 9.0, row_r.r - 6.0, row_r.cy() + 9.0);
                let is_red = w.level == SafetyLevel::Restricted;
                let tip = format!("{}\n{}", w.title, w.message);
                self.draw_warn_badge(&rt, &brush, HitId::SidebarWarn(idx), badge_r, is_red, &tip);
            }

            sy += 36.0;
        }

        // + Add game button
        let add_r = Rect::new(10.0, sy + 6.0, SIDEBAR_W - 10.0, sy + 36.0);
        self.draw_button(
            &rt,
            &brush,
            HitId::AddGameBtn,
            add_r,
            "+ Add game",
            BtnStyle::Secondary,
            self.fonts.center_med.clone(),
            None,
        );

        // Sidebar footer divider + minimal Settings cog button
        let fy = win_h - footer_h;
        unsafe {
            brush.SetColor(&pal.border);
            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y: snap_half_px(fy, eff) },
                D2D_POINT_2F { x: SIDEBAR_W, y: snap_half_px(fy, eff) },
                &brush,
                1.0 / eff,
                None,
            );
        }

        let set_r = Rect::new(14.0, fy + 10.0, 50.0, fy + 46.0);
        let set_active = self.view == MainView::Settings;
        let set_hv = self.hover_val(&HitId::SettingsBtn);
        let set_bg = if set_active {
            pal.surface
        } else {
            lerp_color(pal.header_bg, pal.surface_hover, set_hv)
        };
        self.draw_fill_rr(&rt, &brush, set_r, 8.0, set_bg);
        if set_active || set_hv > 0.01 {
            let brd = if set_active {
                pal.accent_primary
            } else {
                lerp_color(pal.header_bg, pal.border_strong, set_hv)
            };
            self.draw_stroke_rr(&rt, &brush, set_r, 8.0, brd);
        }
        let cog_col = if set_active {
            pal.accent_primary
        } else {
            lerp_color(pal.ink_muted, pal.ink, set_hv)
        };
        self.draw_cog_icon(&rt, &brush, set_r.cx(), set_r.cy(), cog_col);
        self.hits.push(HitItem {
            id: HitId::SettingsBtn,
            rect: set_r,
            cursor_hand: true,
            tooltip: Some("Settings".to_string()),
        });

        // ---- MAIN PANE (CLIPPED) ----
        let main_clip = Rect::new(SIDEBAR_W + 1.0, 0.0, win_w, win_h);
        unsafe {
            rt.PushAxisAlignedClip(&main_clip.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let content_l = SIDEBAR_W + MAIN_PAD_X;
        let content_r = win_w - MAIN_PAD_X;
        let content_w = (content_r - content_l).max(360.0);
        let mut y = 40.0 - self.scroll_y;

        match self.view {
            MainView::Profile => {
                if let Some(profile) = cfg.profiles.get(selected_profile) {
                    y = self.render_profile_view(
                        &rt,
                        &brush,
                        profile,
                        &cfg,
                        content_l,
                        content_r,
                        content_w,
                        y,
                        capturing_row,
                        capturing_slot,
                        phys_mask,
                        out_mask,
                        ext_phys_mask,
                        ext_out_mask,
                        auto_paused,
                        typing_active,
                        animated,
                    );
                }
            }
            MainView::AddGame => {
                y = self.render_add_game_view(&rt, &brush, content_l, content_r, content_w, y);
            }
            MainView::Settings => {
                y = self.render_settings_view(
                    &rt,
                    &brush,
                    &cfg,
                    content_l,
                    content_r,
                    content_w,
                    y,
                    capturing_hotkey,
                    animated,
                );
            }
        }

        let total_content_h = (y + self.scroll_y) + 28.0;
        self.max_scroll = (total_content_h - win_h).max(0.0);
        if self.scroll_y > self.max_scroll {
            self.scroll_y = self.max_scroll;
        }

        unsafe {
            rt.PopAxisAlignedClip();
        }

        // ---- BUILT-IN WINDOW CONTROLS (unclipped, top-right) ----
        self.draw_window_controls(&rt, &brush, win_w);

        // ---- POPOVER (unclipped) ----
        if let Some(pop) = self.popover.clone() {
            self.render_popover(&rt, &brush, &pop);
        }

        // ---- HOVER TOOLTIP (unclipped) ----
        self.render_tooltip(&rt, &brush);

        // ---- CRISP 1PX OUTER GLASS RIM ----
        let rim = Rect::new(0.0, 0.0, win_w, win_h);
        self.draw_stroke_rr(&rt, &brush, rim, 10.0, pal.border);

        let hr = unsafe { rt.EndDraw(None, None) };
        if hr.is_err() {
            self.rt = None;
            self.brush = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_profile_view(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        profile: &Profile,
        cfg: &AppConfig,
        l: f32,
        r: f32,
        w: f32,
        mut y: f32,
        capturing_row: Option<usize>,
        capturing_slot: usize,
        phys_mask: [u64; 2],
        out_mask: [u64; 2],
        ext_phys_mask: [u64; 2],
        ext_out_mask: [u64; 2],
        auto_paused: bool,
        typing_active: bool,
        animated: bool,
    ) -> f32 {
        let pal = self.pal;

        // Header row
        let mut rx = r;
        if !profile.is_global() {
            let del_r = Rect::new(rx - 68.0, y + 4.0, rx, y + 32.0);
            self.draw_button(
                rt,
                b,
                HitId::DeleteProfileBtn,
                del_r,
                "Delete",
                BtnStyle::Danger,
                self.fonts.center_sm.clone(),
                None,
            );
            rx -= 76.0;
        }
        let rst_r = Rect::new(rx - 64.0, y + 4.0, rx, y + 32.0);
        self.draw_button(
            rt,
            b,
            HitId::ResetProfileBtn,
            rst_r,
            "Reset",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            Some("Reset pairs to default"),
        );
        rx -= 74.0;

        let sw_r = Rect::new(rx - 42.0, y + 7.0, rx, y + 29.0);
        self.draw_switch(rt, b, HitId::ProfileToggle, sw_r, profile.enabled, animated);
        self.draw_text(
            rt,
            b,
            "Active",
            &self.fonts.right_sm,
            Rect::new(sw_r.l - 52.0, y + 4.0, sw_r.l - 8.0, y + 32.0),
            pal.ink_muted,
        );

        let title_r = Rect::new(l, y, (sw_r.l - 60.0).max(l + 100.0), y + 30.0);
        let disp_name = profile.display_name();
        self.draw_text(rt, b, &disp_name, &self.fonts.title, title_r, pal.ink);
        if let Some(exe) = &profile.exe {
            self.draw_text(
                rt,
                b,
                exe,
                &self.fonts.mono,
                Rect::new(l, y + 28.0, r - 200.0, y + 46.0),
                pal.ink_muted,
            );
            y += 52.0;
        } else {
            self.draw_text(
                rt,
                b,
                "Default profile for apps without a game profile",
                &self.fonts.small_muted,
                Rect::new(l, y + 28.0, r - 200.0, y + 46.0),
                pal.ink_muted,
            );
            y += 52.0;
        }

        // Safety warning banner
        if let Some(warn) = profile.exe.as_deref().and_then(check_game_safety) {
            let is_red = warn.level == SafetyLevel::Restricted;
            let fg = if is_red { pal.accent_red } else { pal.accent_amber };
            let bg = if is_red { pal.accent_red_bg } else { pal.accent_amber_bg };
            let br = Rect::new(l, y, r, y + 54.0);
            self.draw_fill_rr(rt, b, br, 8.0, bg);
            self.draw_stroke_rr(rt, b, br, 8.0, fg);
            self.draw_text(
                rt,
                b,
                warn.title,
                &self.fonts.body_med,
                Rect::new(br.l + 14.0, br.t + 6.0, br.r - 14.0, br.t + 26.0),
                fg,
            );
            self.draw_text(
                rt,
                b,
                warn.message,
                &self.fonts.small,
                Rect::new(br.l + 14.0, br.t + 26.0, br.r - 14.0, br.b - 6.0),
                pal.ink,
            );
            y += 66.0;
        }

        // Dynamic Live Keycap Stage card
        let stage_h = 114.0;
        let stage_r = Rect::new(l, y, r, y + stage_h);
        self.draw_fill_rr(rt, b, stage_r, 8.0, pal.surface);
        self.draw_stroke_rr(rt, b, stage_r, 8.0, pal.border);

        let status_text = if auto_paused {
            "Auto-paused (Restricted)".to_string()
        } else if !cfg.global_enabled || !profile.enabled {
            "SOCD paused".to_string()
        } else if typing_active {
            "Typing pause active".to_string()
        } else {
            let mode_lbl = profile
                .mappings
                .first()
                .map(|m| m.mode.label())
                .unwrap_or("No pairs");
            format!("Active · {mode_lbl}")
        };
        let status_col = if auto_paused {
            pal.accent_red
        } else if typing_active {
            pal.accent_amber
        } else if !cfg.global_enabled || !profile.enabled {
            pal.ink_muted
        } else {
            pal.accent_primary
        };
        self.draw_text(
            rt,
            b,
            &status_text,
            &self.fonts.headline,
            Rect::new(stage_r.l + 18.0, stage_r.t + 24.0, stage_r.l + 270.0, stage_r.t + 50.0),
            status_col,
        );
        self.draw_text(
            rt,
            b,
            "Press mapped keys to test live SOCD output.",
            &self.fonts.small_muted,
            Rect::new(stage_r.l + 18.0, stage_r.t + 52.0, stage_r.l + 290.0, stage_r.t + 74.0),
            pal.ink_muted,
        );

        let wasd = [SC_W, SC_A, SC_S, SC_D];
        let arrows = [SC_UP, SC_LEFT, SC_DOWN, SC_RIGHT];
        let has_wasd = profile.mappings.is_empty()
            || profile
                .mappings
                .iter()
                .any(|m| wasd.contains(&m.key_a) || wasd.contains(&m.key_b));
        let has_arrows = profile
            .mappings
            .iter()
            .any(|m| arrows.contains(&m.key_a) || arrows.contains(&m.key_b));

        // Collect up to 6 extra unique mapped keys outside WASD / Arrows clusters
        let mut extras: Vec<u16> = Vec::new();
        for m in &profile.mappings {
            for &k in &[m.key_a, m.key_b] {
                if (!has_wasd || !wasd.contains(&k))
                    && (!has_arrows || !arrows.contains(&k))
                    && !extras.contains(&k)
                    && extras.len() < 6
                {
                    extras.push(k);
                }
            }
        }

        let tile = 36.0;
        let gap = 5.0;
        let cluster_w = tile * 3.0 + gap * 2.0;
        let sep = 18.0;

        let mut total_keys_w = 0.0;
        let mut groups = 0usize;
        if has_wasd {
            total_keys_w += cluster_w;
            groups += 1;
        }
        if has_arrows {
            if groups > 0 {
                total_keys_w += sep;
            }
            total_keys_w += cluster_w;
            groups += 1;
        }
        if !extras.is_empty() {
            if groups > 0 {
                total_keys_w += sep;
            }
            let extra_cols = (extras.len().min(3)) as f32;
            total_keys_w += extra_cols * tile + (extra_cols - 1.0).max(0.0) * gap;
        }

        let mut kx = stage_r.r - 20.0 - total_keys_w;
        let ky = stage_r.t + 17.0;

        for (present, keys) in [
            (has_wasd, [SC_W, SC_A, SC_S, SC_D]),
            (has_arrows, [SC_UP, SC_LEFT, SC_DOWN, SC_RIGHT]),
        ] {
            if !present {
                continue;
            }
            let top_r = Rect::new(kx + tile + gap, ky, kx + tile * 2.0 + gap, ky + tile);
            let left_r = Rect::new(kx, ky + tile + gap, kx + tile, ky + tile * 2.0 + gap);
            let down_r = Rect::new(
                kx + tile + gap,
                ky + tile + gap,
                kx + tile * 2.0 + gap,
                ky + tile * 2.0 + gap,
            );
            let right_r = Rect::new(
                kx + (tile + gap) * 2.0,
                ky + tile + gap,
                kx + (tile + gap) * 2.0 + tile,
                ky + tile * 2.0 + gap,
            );
            for (sc, tr) in [
                (keys[0], top_r),
                (keys[1], left_r),
                (keys[2], down_r),
                (keys[3], right_r),
            ] {
                let p_on = mask_has_key(sc, phys_mask, ext_phys_mask);
                let o_on = mask_has_key(sc, out_mask, ext_out_mask);
                self.draw_keycap_tile(rt, b, sc, tr, p_on, o_on, animated);
            }
            kx += cluster_w + sep;
        }

        for (i, &sc) in extras.iter().enumerate() {
            let row = i / 3;
            let col = i % 3;
            let tr = Rect::new(
                kx + col as f32 * (tile + gap),
                ky + row as f32 * (tile + gap),
                kx + col as f32 * (tile + gap) + tile,
                ky + row as f32 * (tile + gap) + tile,
            );
            let p_on = mask_has_key(sc, phys_mask, ext_phys_mask);
            let o_on = mask_has_key(sc, out_mask, ext_out_mask);
            self.draw_keycap_tile(rt, b, sc, tr, p_on, o_on, animated);
        }

        y += stage_h + 20.0;

        // Key Pairs header + presets
        self.draw_text(
            rt,
            b,
            "Key pairs",
            &self.fonts.headline,
            Rect::new(l, y, l + 160.0, y + 28.0),
            pal.ink,
        );
        let pair_r = Rect::new(r - 64.0, y, r, y + 28.0);
        let arr_r = Rect::new(pair_r.l - 80.0, y, pair_r.l - 6.0, y + 28.0);
        let wasd_r = Rect::new(arr_r.l - 76.0, y, arr_r.l - 6.0, y + 28.0);
        self.draw_button(
            rt,
            b,
            HitId::PresetWasd,
            wasd_r,
            "+ WASD",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );
        self.draw_button(
            rt,
            b,
            HitId::PresetArrows,
            arr_r,
            "+ Arrows",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );
        self.draw_button(
            rt,
            b,
            HitId::PresetPair,
            pair_r,
            "+ Pair",
            BtnStyle::Primary,
            self.fonts.center_sm.clone(),
            None,
        );
        y += 38.0;

        // Count key occurrences for duplicate detection
        let mut counts: HashMap<u16, usize> = HashMap::new();
        for m in &profile.mappings {
            *counts.entry(m.key_a).or_insert(0) += 1;
            *counts.entry(m.key_b).or_insert(0) += 1;
        }

        if profile.mappings.is_empty() {
            let empty_r = Rect::new(l, y, r, y + 52.0);
            self.draw_fill_rr(rt, b, empty_r, 8.0, pal.surface);
            self.draw_stroke_rr(rt, b, empty_r, 8.0, pal.border);
            self.draw_text(
                rt,
                b,
                "No key pairs configured. Use + WASD, + Arrows, or + Pair.",
                &self.fonts.small_muted,
                Rect::new(empty_r.l + 16.0, empty_r.t, empty_r.r - 16.0, empty_r.b),
                pal.ink_muted,
            );
            y += 64.0;
        } else {
            for (i, m) in profile.mappings.iter().enumerate() {
                let row_r = Rect::new(l, y, r, y + 48.0);
                self.draw_fill_rr(rt, b, row_r, 8.0, pal.surface);
                self.draw_stroke_rr(rt, b, row_r, 8.0, pal.border);

                let cap_a = capturing_row == Some(i) && capturing_slot == 0;
                let cap_b = capturing_row == Some(i) && capturing_slot == 1;
                let lbl_a = if cap_a {
                    "Press key (Esc)...".to_string()
                } else {
                    scancode_name(m.key_a)
                };
                let lbl_b = if cap_b {
                    "Press key (Esc)...".to_string()
                } else {
                    scancode_name(m.key_b)
                };

                let key_w = if cap_a || cap_b { 132.0 } else { 96.0 };
                let ka_r = Rect::new(row_r.l + 12.0, row_r.t + 8.0, row_r.l + 12.0 + key_w, row_r.b - 10.0);
                let swap_r = Rect::new(ka_r.r + 8.0, row_r.t + 10.0, ka_r.r + 36.0, row_r.b - 10.0);
                let kb_r = Rect::new(swap_r.r + 8.0, row_r.t + 8.0, swap_r.r + 8.0 + key_w, row_r.b - 10.0);

                self.draw_button(
                    rt,
                    b,
                    HitId::KeyA(i),
                    ka_r,
                    &lbl_a,
                    BtnStyle::Keycap,
                    if cap_a { self.fonts.center_sm.clone() } else { self.fonts.keycap.clone() },
                    None,
                );
                self.draw_button(
                    rt,
                    b,
                    HitId::SwapMapping(i),
                    swap_r,
                    "⇄",
                    BtnStyle::Secondary,
                    self.fonts.center_med.clone(),
                    Some("Swap Key A and Key B"),
                );
                self.draw_button(
                    rt,
                    b,
                    HitId::KeyB(i),
                    kb_r,
                    &lbl_b,
                    BtnStyle::Keycap,
                    if cap_b { self.fonts.center_sm.clone() } else { self.fonts.keycap.clone() },
                    None,
                );

                let rm_r = Rect::new(row_r.r - 36.0, row_r.t + 10.0, row_r.r - 10.0, row_r.b - 10.0);
                self.draw_button(
                    rt,
                    b,
                    HitId::RemoveMapping(i),
                    rm_r,
                    "×",
                    BtnStyle::Danger,
                    self.fonts.center_med.clone(),
                    Some("Remove pair"),
                );

                let is_dup = counts.get(&m.key_a).copied().unwrap_or(0) > 1
                    || counts.get(&m.key_b).copied().unwrap_or(0) > 1;
                let mut drop_r_edge = rm_r.l - 10.0;
                if is_dup {
                    let dup_r = Rect::new(drop_r_edge - 22.0, row_r.cy() - 10.0, drop_r_edge, row_r.cy() + 10.0);
                    self.draw_warn_badge(rt, b, HitId::DupWarn(i), dup_r, false, TIP_DUP_KEY);
                    drop_r_edge = dup_r.l - 8.0;
                }

                let drop_l = (kb_r.r + 12.0).max(drop_r_edge - 160.0);
                let drop_r = Rect::new(drop_l, row_r.t + 9.0, drop_r_edge, row_r.b - 9.0);
                let mode_lbl = format!("{}  ▾", m.mode.label());
                self.draw_button(
                    rt,
                    b,
                    HitId::ModeDrop(i),
                    drop_r,
                    &mode_lbl,
                    BtnStyle::Secondary,
                    self.fonts.center_med.clone(),
                    Some(m.mode.description()),
                );

                y += 56.0;
            }
        }

        y += 14.0;

        // Smart Typing Guard card
        self.draw_text(
            rt,
            b,
            "Smart Typing Guard",
            &self.fonts.headline,
            Rect::new(l, y, l + 220.0, y + 26.0),
            pal.ink,
        );
        y += 32.0;

        let card_r = Rect::new(l, y, r, y + 88.0);
        self.draw_fill_rr(rt, b, card_r, 8.0, pal.surface);
        self.draw_stroke_rr(rt, b, card_r, 8.0, pal.border);

        // Row 1: Pause while typing
        let l1_txt = "Pause while typing";
        let l1_w = self.measure_text_w(l1_txt, &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            l1_txt,
            &self.fonts.body_med,
            Rect::new(
                card_r.l + 16.0,
                card_r.t + 10.0,
                card_r.l + 16.0 + l1_w + 4.0,
                card_r.t + 36.0,
            ),
            pal.ink,
        );
        self.draw_info_badge(
            rt,
            b,
            HitId::InfoTyping,
            Rect::new(
                card_r.l + 16.0 + l1_w + 10.0,
                card_r.t + 14.0,
                card_r.l + 16.0 + l1_w + 28.0,
                card_r.t + 32.0,
            ),
            TIP_TYPING,
        );
        self.draw_switch(
            rt,
            b,
            HitId::SmartTypingToggle,
            Rect::new(card_r.r - 58.0, card_r.t + 12.0, card_r.r - 16.0, card_r.t + 34.0),
            profile.smart_typing.enabled,
            animated,
        );

        unsafe {
            b.SetColor(&pal.border);
            rt.DrawLine(
                D2D_POINT_2F { x: card_r.l + 16.0, y: card_r.t + 44.0 },
                D2D_POINT_2F { x: card_r.r - 16.0, y: card_r.t + 44.0 },
                b,
                1.0 / self.eff_scale(),
                None,
            );
        }

        // Row 2: Right-hand typing zone
        let l2_txt = "Right-hand typing zone";
        let l2_w = self.measure_text_w(l2_txt, &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            l2_txt,
            &self.fonts.body_med,
            Rect::new(
                card_r.l + 16.0,
                card_r.t + 52.0,
                card_r.l + 16.0 + l2_w + 4.0,
                card_r.t + 78.0,
            ),
            pal.ink,
        );
        self.draw_info_badge(
            rt,
            b,
            HitId::InfoRightHand,
            Rect::new(
                card_r.l + 16.0 + l2_w + 10.0,
                card_r.t + 56.0,
                card_r.l + 16.0 + l2_w + 28.0,
                card_r.t + 74.0,
            ),
            TIP_RIGHT_HAND,
        );
        self.draw_switch(
            rt,
            b,
            HitId::RightHandToggle,
            Rect::new(card_r.r - 58.0, card_r.t + 54.0, card_r.r - 16.0, card_r.t + 76.0),
            profile.smart_typing.right_hand_trigger,
            animated,
        );

        y += 88.0 + 16.0;
        let _ = w;
        y
    }

    fn render_add_game_view(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        l: f32,
        r: f32,
        _w: f32,
        mut y: f32,
    ) -> f32 {
        let pal = self.pal;

        self.draw_text(
            rt,
            b,
            "Add game profile",
            &self.fonts.title,
            Rect::new(l, y, r - 100.0, y + 32.0),
            pal.ink,
        );
        self.draw_button(
            rt,
            b,
            HitId::CancelAddGameBtn,
            Rect::new(r - 76.0, y + 3.0, r, y + 31.0),
            "Cancel",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );
        y += 46.0;

        self.draw_button(
            rt,
            b,
            HitId::RefreshAppsBtn,
            Rect::new(l, y, l + 84.0, y + 30.0),
            "Refresh",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );
        self.draw_button(
            rt,
            b,
            HitId::BrowseExeBtn,
            Rect::new(l + 92.0, y, l + 206.0, y + 30.0),
            "Browse .exe…",
            BtnStyle::Primary,
            self.fonts.center_sm.clone(),
            None,
        );
        y += 44.0;

        let apps = self.running_apps.clone();
        if apps.is_empty() {
            let empty_r = Rect::new(l, y, r, y + 60.0);
            self.draw_fill_rr(rt, b, empty_r, 8.0, pal.surface);
            self.draw_stroke_rr(rt, b, empty_r, 8.0, pal.border);
            self.draw_text(
                rt,
                b,
                "No running apps detected. Click Refresh or Browse .exe…",
                &self.fonts.small_muted,
                Rect::new(empty_r.l + 16.0, empty_r.t, empty_r.r - 16.0, empty_r.b),
                pal.ink_muted,
            );
            y += 72.0;
        } else {
            let row_h = 40.0;
            let card_h = apps.len() as f32 * row_h;
            let card_r = Rect::new(l, y, r, y + card_h);
            self.draw_fill_rr(rt, b, card_r, 8.0, pal.surface);
            self.draw_stroke_rr(rt, b, card_r, 8.0, pal.border);

            for (i, exe) in apps.iter().enumerate() {
                let ry = y + i as f32 * row_h;
                let row_r = Rect::new(l + 2.0, ry + 2.0, r - 2.0, ry + row_h - 2.0);
                let id = HitId::RunningAppRow(i);
                let hv = self.hover_val(&id);
                if hv > 0.01 {
                    let bg = lerp_color(pal.surface, pal.surface_hover, hv);
                    self.draw_fill_rr(rt, b, row_r, 6.0, bg);
                }

                self.draw_text(
                    rt,
                    b,
                    exe,
                    &self.fonts.body_med,
                    Rect::new(row_r.l + 14.0, row_r.t, row_r.r - 130.0, row_r.b),
                    pal.ink,
                );

                if let Some(warn) = check_game_safety(exe) {
                    let (tag, col, bg) = match warn.level {
                        SafetyLevel::Restricted => ("RESTRICTED", pal.accent_red, pal.accent_red_bg),
                        SafetyLevel::Caution => ("CAUTION", pal.accent_amber, pal.accent_amber_bg),
                        SafetyLevel::NeutralRequired => {
                            ("NEUTRAL", pal.accent_amber, pal.accent_amber_bg)
                        }
                    };
                    let tag_r = Rect::new(row_r.r - 96.0, row_r.cy() - 10.0, row_r.r - 12.0, row_r.cy() + 10.0);
                    self.draw_fill_rr(rt, b, tag_r, 4.0, bg);
                    self.draw_stroke_rr(rt, b, tag_r, 4.0, col);
                    self.draw_text(rt, b, tag, &self.fonts.center_sm, tag_r, col);
                }

                if i + 1 < apps.len() {
                    unsafe {
                        b.SetColor(&pal.border);
                        rt.DrawLine(
                            D2D_POINT_2F { x: l + 14.0, y: ry + row_h },
                            D2D_POINT_2F { x: r - 14.0, y: ry + row_h },
                            b,
                            1.0 / self.eff_scale(),
                            None,
                        );
                    }
                }

                self.hits.push(HitItem {
                    id,
                    rect: row_r,
                    cursor_hand: true,
                    tooltip: None,
                });
            }
            y += card_h + 16.0;
        }
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_view(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        cfg: &AppConfig,
        l: f32,
        r: f32,
        w: f32,
        mut y: f32,
        capturing_hotkey: bool,
        animated: bool,
    ) -> f32 {
        let pal = self.pal;

        self.draw_text(
            rt,
            b,
            "Settings",
            &self.fonts.title,
            Rect::new(l, y, r, y + 32.0),
            pal.ink,
        );
        y += 46.0;

        // ---- Appearance card ----
        self.draw_text(
            rt,
            b,
            "Appearance",
            &self.fonts.headline,
            Rect::new(l, y, r, y + 24.0),
            pal.ink,
        );
        y += 30.0;

        let app_r = Rect::new(l, y, r, y + 272.0);
        self.draw_fill_rr(rt, b, app_r, 8.0, pal.surface);
        self.draw_stroke_rr(rt, b, app_r, 8.0, pal.border);

        self.draw_text(
            rt,
            b,
            "Theme",
            &self.fonts.body_med,
            Rect::new(app_r.l + 16.0, app_r.t + 12.0, app_r.l + 160.0, app_r.t + 32.0),
            pal.ink,
        );

        // 4 theme preview cards in a responsive 4-column row
        let card_gap = 10.0;
        let avail_cards = (w - 32.0 - card_gap * 3.0).max(200.0);
        let tw = avail_cards / 4.0;
        let th = 56.0;
        for (i, &tid) in ThemeId::ALL.iter().enumerate() {
            let cx = app_r.l + 16.0 + i as f32 * (tw + card_gap);
            let cr = Rect::new(cx, app_r.t + 38.0, cx + tw, app_r.t + 38.0 + th);
            let tpal = Palette::from_theme(tid, false);
            let selected = cfg.theme == tid;
            let id = HitId::ThemeCard(i);
            let hv = self.hover_val(&id);

            self.draw_fill_rr(rt, b, cr, 6.0, tpal.canvas_bg);
            let brd = if selected {
                pal.accent_primary
            } else {
                lerp_color(pal.border, pal.border_strong, hv)
            };
            self.draw_stroke_rr(rt, b, cr, 6.0, brd);

            // Mini swatches
            let sw_s = 13.0;
            self.draw_fill_rr(
                rt,
                b,
                Rect::new(cr.l + 9.0, cr.t + 9.0, cr.l + 9.0 + sw_s, cr.t + 9.0 + sw_s),
                3.0,
                tpal.surface,
            );
            self.draw_fill_rr(
                rt,
                b,
                Rect::new(cr.l + 26.0, cr.t + 9.0, cr.l + 26.0 + sw_s, cr.t + 9.0 + sw_s),
                3.0,
                tpal.accent_primary,
            );
            self.draw_text(
                rt,
                b,
                tid.label(),
                &self.fonts.body_med,
                Rect::new(cr.l + 9.0, cr.b - 25.0, cr.r - 6.0, cr.b - 6.0),
                tpal.ink,
            );

            self.hits.push(HitItem {
                id,
                rect: cr,
                cursor_hand: true,
                tooltip: None,
            });
        }

        // Glass mode switch
        let glass_y = app_r.t + 108.0;
        let glass_lbl_w = self.measure_text_w("Glass mode", &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            "Glass mode",
            &self.fonts.body_med,
            Rect::new(app_r.l + 16.0, glass_y, app_r.l + 16.0 + glass_lbl_w + 4.0, glass_y + 28.0),
            pal.ink,
        );
        self.draw_text(
            rt,
            b,
            "Translucent frosted acrylic backdrop",
            &self.fonts.small_muted,
            Rect::new(app_r.l + 16.0 + glass_lbl_w + 12.0, glass_y, app_r.r - 76.0, glass_y + 28.0),
            pal.ink_muted,
        );
        self.draw_switch(
            rt,
            b,
            HitId::GlassToggle,
            Rect::new(app_r.r - 58.0, glass_y + 3.0, app_r.r - 16.0, glass_y + 25.0),
            cfg.glass_mode,
            animated,
        );

        // UI Scale smooth draggable slider (85% - 130%, step 5%)
        let scale_y = app_r.t + 148.0;
        self.draw_text(
            rt,
            b,
            "UI Scale",
            &self.fonts.body_med,
            Rect::new(app_r.l + 16.0, scale_y, app_r.l + 120.0, scale_y + 28.0),
            pal.ink,
        );
        let lbl_w = 46.0;
        let track_w = (w - 180.0).clamp(160.0, 260.0);
        let track_r = Rect::new(
            app_r.r - 16.0 - lbl_w - 10.0 - track_w,
            scale_y + 3.0,
            app_r.r - 16.0 - lbl_w - 10.0,
            scale_y + 25.0,
        );
        self.scale_track_rect = track_r;
        self.draw_fill_rr(rt, b, track_r, 6.0, pal.recess_well);
        self.draw_stroke_rr(rt, b, track_r, 6.0, pal.recess_border);

        let frac = ((cfg.ui_scale as f32 - 85.0) / 45.0).clamp(0.0, 1.0);
        let fill_w = (track_r.w() * frac).max(12.0).min(track_r.w());
        let fill_r = Rect::new(track_r.l, track_r.t, track_r.l + fill_w, track_r.b);
        self.draw_fill_rr(rt, b, fill_r, 6.0, pal.accent_primary);

        let thumb_w = 10.0;
        let thumb_cx = (track_r.l + thumb_w * 0.5)
            + ((track_r.w() - thumb_w) * frac);
        let thumb_r = Rect::new(
            thumb_cx - thumb_w * 0.5,
            track_r.t - 1.0,
            thumb_cx + thumb_w * 0.5,
            track_r.b + 1.0,
        );
        self.draw_fill_rr(rt, b, thumb_r, 4.0, pal.ink_on_primary);
        self.draw_stroke_rr(rt, b, thumb_r, 4.0, pal.border_strong);

        let scale_lbl = format!("{}%", cfg.ui_scale);
        self.draw_text(
            rt,
            b,
            &scale_lbl,
            &self.fonts.mono,
            Rect::new(track_r.r + 10.0, scale_y, app_r.r - 16.0, scale_y + 28.0),
            pal.ink,
        );
        self.hits.push(HitItem {
            id: HitId::ScaleSlider,
            rect: track_r,
            cursor_hand: true,
            tooltip: None,
        });

        // UI Font dropdown
        let font_y = app_r.t + 190.0;
        self.draw_text(
            rt,
            b,
            "UI Font",
            &self.fonts.body_med,
            Rect::new(app_r.l + 16.0, font_y, app_r.l + 120.0, font_y + 28.0),
            pal.ink,
        );
        let drop_w = (w - 160.0).clamp(180.0, 250.0);
        let font_r = Rect::new(app_r.r - 16.0 - drop_w, font_y, app_r.r - 16.0, font_y + 28.0);
        let font_lbl = format!("{}  ▾", cfg.ui_font);
        self.draw_button(
            rt,
            b,
            HitId::FontDrop,
            font_r,
            &font_lbl,
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );

        // Animations switch
        let anim_y = app_r.t + 232.0;
        let anim_lbl_w = self.measure_text_w("Animations", &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            "Animations",
            &self.fonts.body_med,
            Rect::new(app_r.l + 16.0, anim_y, app_r.l + 16.0 + anim_lbl_w + 4.0, anim_y + 28.0),
            pal.ink,
        );
        self.draw_text(
            rt,
            b,
            "Spring motion & hover transitions",
            &self.fonts.small_muted,
            Rect::new(app_r.l + 16.0 + anim_lbl_w + 12.0, anim_y, app_r.r - 76.0, anim_y + 28.0),
            pal.ink_muted,
        );
        self.draw_switch(
            rt,
            b,
            HitId::AnimationsToggle,
            Rect::new(app_r.r - 58.0, anim_y + 3.0, app_r.r - 16.0, anim_y + 25.0),
            cfg.animations,
            animated,
        );

        y += 272.0 + 20.0;

        // ---- Behavior card ----
        self.draw_text(
            rt,
            b,
            "Behavior",
            &self.fonts.headline,
            Rect::new(l, y, r, y + 24.0),
            pal.ink,
        );
        y += 30.0;

        let beh_r = Rect::new(l, y, r, y + 178.0);
        self.draw_fill_rr(rt, b, beh_r, 8.0, pal.surface);
        self.draw_stroke_rr(rt, b, beh_r, 8.0, pal.border);

        // Start with Windows
        let r1 = beh_r.t + 10.0;
        self.draw_text(
            rt,
            b,
            "Start with Windows",
            &self.fonts.body_med,
            Rect::new(beh_r.l + 16.0, r1, beh_r.l + 220.0, r1 + 26.0),
            pal.ink,
        );
        self.draw_switch(
            rt,
            b,
            HitId::StartupToggle,
            Rect::new(beh_r.r - 58.0, r1 + 2.0, beh_r.r - 16.0, r1 + 24.0),
            cfg.start_with_windows,
            animated,
        );

        // Global toggle hotkey
        let r2 = beh_r.t + 54.0;
        self.draw_text(
            rt,
            b,
            "Global toggle hotkey",
            &self.fonts.body_med,
            Rect::new(beh_r.l + 16.0, r2, beh_r.l + 200.0, r2 + 28.0),
            pal.ink,
        );
        let hk_lbl = if capturing_hotkey {
            "Press key (Esc)...".to_string()
        } else if cfg.toggle_hotkey == 0 {
            "None".to_string()
        } else {
            scancode_name(cfg.toggle_hotkey)
        };
        let mut hk_r_edge = beh_r.r - 16.0;
        if cfg.toggle_hotkey != 0 && !capturing_hotkey {
            let clr_r = Rect::new(hk_r_edge - 58.0, r2 + 1.0, hk_r_edge, r2 + 27.0);
            self.draw_button(
                rt,
                b,
                HitId::HotkeyClearBtn,
                clr_r,
                "Clear",
                BtnStyle::Secondary,
                self.fonts.center_sm.clone(),
                None,
            );
            hk_r_edge = clr_r.l - 8.0;
        }
        let hk_w = if capturing_hotkey { 132.0 } else { 96.0 };
        let hk_r = Rect::new(hk_r_edge - hk_w, r2, hk_r_edge, r2 + 28.0);
        self.draw_button(
            rt,
            b,
            HitId::HotkeyBtn,
            hk_r,
            &hk_lbl,
            BtnStyle::Keycap,
            if capturing_hotkey { self.fonts.center_sm.clone() } else { self.fonts.keycap.clone() },
            None,
        );

        // Hotkey audio cue
        let r3 = beh_r.t + 98.0;
        let audio_lbl_w = self.measure_text_w("Hotkey audio cue", &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            "Hotkey audio cue",
            &self.fonts.body_med,
            Rect::new(beh_r.l + 16.0, r3, beh_r.l + 16.0 + audio_lbl_w + 4.0, r3 + 26.0),
            pal.ink,
        );
        self.draw_text(
            rt,
            b,
            "Quiet high/low tone when toggled mid-game",
            &self.fonts.small_muted,
            Rect::new(beh_r.l + 16.0 + audio_lbl_w + 12.0, r3, beh_r.r - 74.0, r3 + 26.0),
            pal.ink_muted,
        );
        self.draw_switch(
            rt,
            b,
            HitId::AudioCueToggle,
            Rect::new(beh_r.r - 58.0, r3 + 2.0, beh_r.r - 16.0, r3 + 24.0),
            cfg.hotkey_audio_cue,
            animated,
        );

        // Auto-pause restricted games
        let r4 = beh_r.t + 142.0;
        let ap_lbl_w = self.measure_text_w("Auto-pause restricted games", &self.fonts.body_med);
        self.draw_text(
            rt,
            b,
            "Auto-pause restricted games",
            &self.fonts.body_med,
            Rect::new(beh_r.l + 16.0, r4, beh_r.l + 16.0 + ap_lbl_w + 4.0, r4 + 26.0),
            pal.ink,
        );
        self.draw_text(
            rt,
            b,
            "Pause SOCD automatically in CS2, CoD, and Tarkov",
            &self.fonts.small_muted,
            Rect::new(beh_r.l + 16.0 + ap_lbl_w + 12.0, r4, beh_r.r - 74.0, r4 + 26.0),
            pal.ink_muted,
        );
        self.draw_switch(
            rt,
            b,
            HitId::AutoPauseToggle,
            Rect::new(beh_r.r - 58.0, r4 + 2.0, beh_r.r - 16.0, r4 + 24.0),
            cfg.auto_pause_restricted,
            animated,
        );

        y += 178.0 + 20.0;

        // ---- Data card ----
        self.draw_text(
            rt,
            b,
            "Data",
            &self.fonts.headline,
            Rect::new(l, y, r, y + 24.0),
            pal.ink,
        );
        y += 30.0;

        let data_r = Rect::new(l, y, r, y + 52.0);
        self.draw_fill_rr(rt, b, data_r, 8.0, pal.surface);
        self.draw_stroke_rr(rt, b, data_r, 8.0, pal.border);
        self.draw_text(
            rt,
            b,
            "Config folder  (config.toml)",
            &self.fonts.body_med,
            Rect::new(data_r.l + 16.0, data_r.t, data_r.r - 130.0, data_r.b),
            pal.ink,
        );
        self.draw_button(
            rt,
            b,
            HitId::OpenConfigBtn,
            Rect::new(data_r.r - 116.0, data_r.t + 11.0, data_r.r - 16.0, data_r.b - 11.0),
            "Open folder",
            BtnStyle::Secondary,
            self.fonts.center_sm.clone(),
            None,
        );

        y + 64.0
    }

    fn render_popover(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        pop: &PopoverState,
    ) {
        let pal = self.pal;
        match pop.kind {
            PopoverKind::Mode(_) => {
                let pop_w = 290.0;
                let item_h = 42.0;
                let pop_h = SocdMode::LABELS.len() as f32 * item_h + 8.0;
                let pl = (pop.anchor.r - pop_w)
                    .max(SIDEBAR_W + 8.0)
                    .min(self.win_w - pop_w - 8.0);
                let pt = if pop.anchor.b + 4.0 + pop_h <= self.win_h - 8.0 {
                    pop.anchor.b + 4.0
                } else {
                    (pop.anchor.t - 4.0 - pop_h).max(8.0)
                };
                let pr = Rect::new(pl, pt, pl + pop_w, pt + pop_h);

                self.draw_fill_rr(rt, b, pr, 8.0, pal.popover_bg);
                self.draw_stroke_rr(rt, b, pr, 8.0, pal.border_strong);

                for i in 0..SocdMode::LABELS.len() {
                    let iy = pr.t + 4.0 + i as f32 * item_h;
                    let ir = Rect::new(pr.l + 4.0, iy, pr.r - 4.0, iy + item_h);
                    let id = HitId::PopoverItem(i);
                    let hv = self.hover_val(&id);
                    if hv > 0.01 {
                        self.draw_fill_rr(
                            rt,
                            b,
                            ir,
                            6.0,
                            lerp_color(pal.popover_bg, pal.surface_hover, hv),
                        );
                    }
                    self.draw_text(
                        rt,
                        b,
                        SocdMode::LABELS[i],
                        &self.fonts.body_med,
                        Rect::new(ir.l + 10.0, ir.t + 3.0, ir.r - 10.0, ir.t + 21.0),
                        pal.ink,
                    );
                    self.draw_text(
                        rt,
                        b,
                        SocdMode::DESCRIPTIONS[i],
                        &self.fonts.small_muted,
                        Rect::new(ir.l + 10.0, ir.t + 21.0, ir.r - 10.0, ir.b - 3.0),
                        pal.ink_muted,
                    );
                    self.popover_hits.push(HitItem {
                        id,
                        rect: ir,
                        cursor_hand: true,
                        tooltip: None,
                    });
                }
            }
            PopoverKind::Font => {
                let pop_w = pop.anchor.w().max(220.0);
                let item_h = 34.0;
                let pop_h = UI_FONTS.len() as f32 * item_h + 8.0;
                let pl = (pop.anchor.r - pop_w)
                    .max(SIDEBAR_W + 8.0)
                    .min(self.win_w - pop_w - 8.0);
                let pt = if pop.anchor.b + 4.0 + pop_h <= self.win_h - 8.0 {
                    pop.anchor.b + 4.0
                } else {
                    (pop.anchor.t - 4.0 - pop_h).max(8.0)
                };
                let pr = Rect::new(pl, pt, pl + pop_w, pt + pop_h);

                self.draw_fill_rr(rt, b, pr, 8.0, pal.popover_bg);
                self.draw_stroke_rr(rt, b, pr, 8.0, pal.border_strong);

                for (i, &name) in UI_FONTS.iter().enumerate() {
                    let iy = pr.t + 4.0 + i as f32 * item_h;
                    let ir = Rect::new(pr.l + 4.0, iy, pr.r - 4.0, iy + item_h);
                    let id = HitId::FontPopoverItem(i);
                    let hv = self.hover_val(&id);
                    if hv > 0.01 {
                        self.draw_fill_rr(
                            rt,
                            b,
                            ir,
                            6.0,
                            lerp_color(pal.popover_bg, pal.surface_hover, hv),
                        );
                    }
                    self.draw_text(
                        rt,
                        b,
                        name,
                        &self.fonts.body_med,
                        Rect::new(ir.l + 10.0, ir.t, ir.r - 10.0, ir.b),
                        pal.ink,
                    );
                    self.popover_hits.push(HitItem {
                        id,
                        rect: ir,
                        cursor_hand: true,
                        tooltip: None,
                    });
                }
            }
        }
    }

    fn render_tooltip(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush) {
        if self.popover.is_some() {
            return;
        }
        let Some(hover) = &self.hover else {
            return;
        };
        let Some(item) = self.hits.iter().find(|h| &h.id == hover) else {
            return;
        };
        let Some(tip) = &item.tooltip else {
            return;
        };
        let pal = self.pal;
        let tw = 260.0;
        let lines = (tip.len() as f32 / 38.0).ceil().max(1.0) + tip.matches('\n').count() as f32;
        let th = (lines * 15.5 + 16.0).clamp(32.0, 140.0);
        let tl = (self.mouse_x + 12.0).min(self.win_w - tw - 10.0).max(8.0);
        let tt = if self.mouse_y + 18.0 + th <= self.win_h - 8.0 {
            self.mouse_y + 18.0
        } else {
            (self.mouse_y - th - 10.0).max(8.0)
        };
        let tr = Rect::new(tl, tt, tl + tw, tt + th);
        self.draw_fill_rr(rt, b, tr, 6.0, pal.popover_bg);
        self.draw_stroke_rr(rt, b, tr, 6.0, pal.border_strong);
        self.draw_text(
            rt,
            b,
            tip,
            &self.fonts.small,
            Rect::new(tr.l + 10.0, tr.t + 8.0, tr.r - 10.0, tr.b - 6.0),
            pal.ink,
        );
    }

    fn handle_click(&mut self, id: HitId) {
        match id {
            HitId::MinBtn => unsafe {
                let _ = ShowWindow(self.hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE);
            },
            HitId::MaxBtn => unsafe {
                if IsZoomed(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                }
            },
            HitId::CloseBtn => unsafe {
                let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            HitId::SidebarProfile(idx) => {
                if let Ok(mut s) = self.shared.lock() {
                    if idx < s.cfg.profiles.len() {
                        s.selected_profile = idx;
                        s.capturing_row = None;
                        s.capturing_hotkey = false;
                        if let Some(hk) = &s.hook {
                            hk.capture_mode.store(false, Ordering::Release);
                        }
                    }
                }
                self.view = MainView::Profile;
                self.scroll_y = 0.0;
                self.popover = None;
            }
            HitId::AddGameBtn => {
                self.running_apps = list_running_exes();
                self.view = MainView::AddGame;
                self.scroll_y = 0.0;
                self.popover = None;
            }
            HitId::SettingsBtn => {
                self.view = MainView::Settings;
                self.scroll_y = 0.0;
                self.popover = None;
            }
            HitId::MasterToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    let next = !s.cfg.global_enabled;
                    s.cfg.global_enabled = next;
                    if let Some(hk) = &s.hook {
                        hk.set_global_enabled(next);
                    }
                    if let Some(t) = &s.tray {
                        t.set_enabled(next);
                    }
                    let _ = s.cfg.save();
                }
            }
            HitId::ProfileToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        p.enabled = !p.enabled;
                        let _ = s.cfg.save();
                        if let Some(hk) = &s.hook {
                            hk.update_config(&s.cfg);
                        }
                    }
                }
            }
            HitId::ResetProfileBtn => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        p.reset_defaults();
                        let _ = s.cfg.save();
                        if let Some(hk) = &s.hook {
                            hk.update_config(&s.cfg);
                        }
                    }
                }
            }
            HitId::DeleteProfileBtn => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if idx < s.cfg.profiles.len() && !s.cfg.profiles[idx].is_global() {
                        s.cfg.profiles.remove(idx);
                        s.selected_profile = s.selected_profile.saturating_sub(1);
                        let _ = s.cfg.save();
                        if let Some(hk) = &s.hook {
                            hk.update_config(&s.cfg);
                        }
                    }
                }
            }
            HitId::PresetWasd => self.add_preset(vec![
                KeyMapping { mode: SocdMode::Opposite, key_a: SC_W, key_b: SC_S },
                KeyMapping { mode: SocdMode::Opposite, key_a: SC_A, key_b: SC_D },
            ]),
            HitId::PresetArrows => self.add_preset(vec![
                KeyMapping { mode: SocdMode::Opposite, key_a: SC_UP, key_b: SC_DOWN },
                KeyMapping { mode: SocdMode::Opposite, key_a: SC_LEFT, key_b: SC_RIGHT },
            ]),
            HitId::PresetPair => self.add_preset(vec![KeyMapping {
                mode: SocdMode::Opposite,
                key_a: SC_A,
                key_b: SC_D,
            }]),
            HitId::KeyA(row) => self.start_capture(row, 0),
            HitId::KeyB(row) => self.start_capture(row, 1),
            HitId::SwapMapping(row) => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        if let Some(m) = p.mappings.get_mut(row) {
                            std::mem::swap(&mut m.key_a, &mut m.key_b);
                            let _ = s.cfg.save();
                            if let Some(hk) = &s.hook {
                                hk.update_config(&s.cfg);
                            }
                        }
                    }
                }
            }
            HitId::ModeDrop(row) => {
                if matches!(self.popover.as_ref().map(|p| &p.kind), Some(PopoverKind::Mode(r)) if *r == row) {
                    self.popover = None;
                } else if let Some(hit) = self.hits.iter().find(|h| h.id == HitId::ModeDrop(row)) {
                    self.popover = Some(PopoverState {
                        kind: PopoverKind::Mode(row),
                        anchor: hit.rect,
                    });
                }
            }
            HitId::PopoverItem(mode_idx) => {
                if let Some(pop) = self.popover.take() {
                    if let PopoverKind::Mode(row) = pop.kind {
                        if let Ok(mut s) = self.shared.lock() {
                            let pidx = s.selected_profile;
                            if let Some(p) = s.cfg.profiles.get_mut(pidx) {
                                if let Some(m) = p.mappings.get_mut(row) {
                                    m.mode = SocdMode::from_index(mode_idx);
                                    let _ = s.cfg.save();
                                    if let Some(hk) = &s.hook {
                                        hk.update_config(&s.cfg);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            HitId::FontDrop => {
                if matches!(self.popover.as_ref().map(|p| &p.kind), Some(PopoverKind::Font)) {
                    self.popover = None;
                } else if let Some(hit) = self.hits.iter().find(|h| h.id == HitId::FontDrop) {
                    self.popover = Some(PopoverState {
                        kind: PopoverKind::Font,
                        anchor: hit.rect,
                    });
                }
            }
            HitId::FontPopoverItem(idx) => {
                self.popover = None;
                let name = UI_FONTS[idx.min(UI_FONTS.len() - 1)];
                if let Ok(mut s) = self.shared.lock() {
                    s.cfg.ui_font = name.to_string();
                    let _ = s.cfg.save();
                }
                self.fonts = Fonts::new(&self.dwrite, name);
            }
            HitId::RemoveMapping(row) => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        if row < p.mappings.len() {
                            p.mappings.remove(row);
                            let _ = s.cfg.save();
                            if let Some(hk) = &s.hook {
                                hk.update_config(&s.cfg);
                            }
                        }
                    }
                }
            }
            HitId::SmartTypingToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        p.smart_typing.enabled = !p.smart_typing.enabled;
                        let _ = s.cfg.save();
                        if let Some(hk) = &s.hook {
                            hk.update_config(&s.cfg);
                        }
                    }
                }
            }
            HitId::RightHandToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    let idx = s.selected_profile;
                    if let Some(p) = s.cfg.profiles.get_mut(idx) {
                        p.smart_typing.right_hand_trigger = !p.smart_typing.right_hand_trigger;
                        let _ = s.cfg.save();
                        if let Some(hk) = &s.hook {
                            hk.update_config(&s.cfg);
                        }
                    }
                }
            }
            HitId::CancelAddGameBtn => {
                self.view = MainView::Profile;
                self.scroll_y = 0.0;
            }
            HitId::RefreshAppsBtn => {
                self.running_apps = list_running_exes();
            }
            HitId::BrowseExeBtn => {
                if let Some(exe) = browse_exe_dialog(self.hwnd) {
                    self.create_game_profile(exe);
                }
            }
            HitId::RunningAppRow(i) => {
                if let Some(exe) = self.running_apps.get(i).cloned() {
                    self.create_game_profile(exe);
                }
            }
            HitId::ThemeCard(i) => {
                let theme = ThemeId::ALL[i.min(ThemeId::ALL.len() - 1)];
                let glass = if let Ok(mut s) = self.shared.lock() {
                    s.cfg.theme = theme;
                    let _ = s.cfg.save();
                    s.cfg.glass_mode
                } else {
                    true
                };
                self.pal = Palette::from_theme(theme, glass);
                unsafe { apply_window_chrome(self.hwnd, theme, glass) };
            }
            HitId::GlassToggle => {
                let (theme, glass) = if let Ok(mut s) = self.shared.lock() {
                    s.cfg.glass_mode = !s.cfg.glass_mode;
                    let _ = s.cfg.save();
                    (s.cfg.theme, s.cfg.glass_mode)
                } else {
                    return;
                };
                self.pal = Palette::from_theme(theme, glass);
                unsafe { apply_window_chrome(self.hwnd, theme, glass) };
            }
            HitId::ScaleSlider => {}
            HitId::AnimationsToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    s.cfg.animations = !s.cfg.animations;
                    let _ = s.cfg.save();
                }
            }
            HitId::StartupToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    let next = !s.cfg.start_with_windows;
                    if set_start_with_windows(next).is_ok() {
                        s.cfg.start_with_windows = next;
                        let _ = s.cfg.save();
                    }
                }
            }
            HitId::HotkeyBtn => {
                if let Ok(mut s) = self.shared.lock() {
                    s.capturing_hotkey = true;
                    s.capturing_row = None;
                    if let Some(hk) = &s.hook {
                        hk.capture_mode.store(true, Ordering::Release);
                    }
                }
            }
            HitId::HotkeyClearBtn => {
                if let Ok(mut s) = self.shared.lock() {
                    s.cfg.toggle_hotkey = 0;
                    s.capturing_hotkey = false;
                    let _ = s.cfg.save();
                    if let Some(hk) = &s.hook {
                        hk.capture_mode.store(false, Ordering::Release);
                        hk.update_config(&s.cfg);
                    }
                }
            }
            HitId::AudioCueToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    s.cfg.hotkey_audio_cue = !s.cfg.hotkey_audio_cue;
                    let _ = s.cfg.save();
                }
            }
            HitId::AutoPauseToggle => {
                if let Ok(mut s) = self.shared.lock() {
                    s.cfg.auto_pause_restricted = !s.cfg.auto_pause_restricted;
                    let _ = s.cfg.save();
                    if let Some(hk) = &s.hook {
                        hk.update_config(&s.cfg);
                    }
                }
            }
            HitId::OpenConfigBtn => {
                let path = AppConfig::config_path();
                if let Some(dir) = path.parent() {
                    let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
                }
            }
            HitId::SidebarWarn(_)
            | HitId::DupWarn(_)
            | HitId::InfoTyping
            | HitId::InfoRightHand => {}
        }
        self.invalidate();
    }

    fn add_preset(&mut self, pairs: Vec<KeyMapping>) {
        if let Ok(mut s) = self.shared.lock() {
            let idx = s.selected_profile;
            if let Some(p) = s.cfg.profiles.get_mut(idx) {
                p.mappings.extend(pairs);
                let _ = s.cfg.save();
                if let Some(hk) = &s.hook {
                    hk.update_config(&s.cfg);
                }
            }
        }
    }

    fn start_capture(&mut self, row: usize, slot: usize) {
        if let Ok(mut s) = self.shared.lock() {
            s.capturing_row = Some(row);
            s.capturing_slot = slot;
            s.capturing_hotkey = false;
            if let Some(hk) = &s.hook {
                hk.capture_mode.store(true, Ordering::Release);
            }
        }
    }

    fn create_game_profile(&mut self, exe: String) {
        if let Ok(mut s) = self.shared.lock() {
            if let Some(pos) = s.cfg.profiles.iter().position(|p| {
                p.exe
                    .as_deref()
                    .map(|e| e.eq_ignore_ascii_case(&exe))
                    .unwrap_or(false)
            }) {
                s.selected_profile = pos;
            } else {
                let lower = exe.to_ascii_lowercase();
                let is_fighter = lower.contains("tekken")
                    || lower.contains("polaris")
                    || lower.contains("streetfighter")
                    || lower.contains("2xko");
                let mode = if lower.contains("streetfighter6") || lower.contains("2xko") {
                    SocdMode::Neutral
                } else {
                    SocdMode::Opposite
                };
                let mut smart_typing = SmartTypingConfig::default();
                if is_fighter {
                    smart_typing.enabled = false;
                }
                let name = exe.trim_end_matches(".exe").to_string();
                s.cfg.profiles.push(Profile {
                    name,
                    exe: Some(exe),
                    enabled: true,
                    custom_name: false,
                    mappings: vec![
                        KeyMapping { mode, key_a: SC_W, key_b: SC_S },
                        KeyMapping { mode, key_a: SC_A, key_b: SC_D },
                    ],
                    smart_typing,
                });
                s.selected_profile = s.cfg.profiles.len() - 1;
                let _ = s.cfg.save();
                if let Some(hk) = &s.hook {
                    hk.update_config(&s.cfg);
                }
            }
        }
        self.view = MainView::Profile;
        self.scroll_y = 0.0;
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitId> {
        if self.popover.is_some() {
            for h in self.popover_hits.iter().rev() {
                if h.rect.contains(x, y) {
                    return Some(h.id.clone());
                }
            }
            return None;
        }
        for h in self.hits.iter().rev() {
            if h.rect.contains(x, y) {
                return Some(h.id.clone());
            }
        }
        None
    }
}

fn short_key_label(sc: u16) -> String {
    match sc {
        SC_UP => "↑".to_string(),
        SC_DOWN => "↓".to_string(),
        SC_LEFT => "←".to_string(),
        SC_RIGHT => "→".to_string(),
        _ => scancode_name(sc),
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_NCHITTEST => {
            let sx = ((lparam.0 & 0xFFFF) as i16) as i32;
            let sy = (((lparam.0 >> 16) & 0xFFFF) as i16) as i32;
            let mut wr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut wr);
            let border = 6;
            let left = sx < wr.left + border;
            let right = sx >= wr.right - border;
            let top = sy < wr.top + border;
            let bottom = sy >= wr.bottom - border;
            if top && left {
                return LRESULT(HTTOPLEFT as isize);
            }
            if top && right {
                return LRESULT(HTTOPRIGHT as isize);
            }
            if bottom && left {
                return LRESULT(HTBOTTOMLEFT as isize);
            }
            if bottom && right {
                return LRESULT(HTBOTTOMRIGHT as isize);
            }
            if left {
                return LRESULT(HTLEFT as isize);
            }
            if right {
                return LRESULT(HTRIGHT as isize);
            }
            if top {
                return LRESULT(HTTOP as isize);
            }
            if bottom {
                return LRESULT(HTBOTTOM as isize);
            }
            let eff = st.eff_scale();
            let lx = (sx - wr.left) as f32 / eff;
            let ly = (sy - wr.top) as f32 / eff;
            if ly < 52.0 && st.hit_test(lx, ly).is_none() {
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_NCLBUTTONDBLCLK => {
            if wparam.0 as u32 == HTCAPTION {
                if IsZoomed(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let eff = st.eff_scale();
            mmi.ptMinTrackSize.x = (MIN_WIN_W * eff).round() as i32;
            mmi.ptMinTrackSize.y = (MIN_WIN_H * eff).round() as i32;
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 as u32 != SIZE_MINIMIZED {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                if let Some(rt) = &st.rt {
                    let _ = rt.Resize(&D2D_SIZE_U { width: w.max(1), height: h.max(1) });
                }
                let eff = st.eff_scale();
                st.win_w = w.max(1) as f32 / eff;
                st.win_h = h.max(1) as f32 / eff;
                st.invalidate();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            st.render();
            let _ = ValidateRect(hwnd, None);
            LRESULT(0)
        }
        WM_APP_SYNC => {
            st.invalidate();
            LRESULT(0)
        }
        WM_APP_THEME_READY => {
            if let Ok(s) = st.shared.lock() {
                if s.cfg.theme == ThemeId::Wallpaper {
                    st.pal = Palette::from_theme(s.cfg.theme, s.cfg.glass_mode);
                }
            }
            st.invalidate();
            LRESULT(0)
        }
        WM_APP_ANIM => {
            st.step_animations();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !st.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                st.tracking_mouse = true;
            }
            let eff = st.eff_scale();
            let x = ((lparam.0 & 0xFFFF) as i16) as f32 / eff;
            let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / eff;
            st.mouse_x = x;
            st.mouse_y = y;
            if st.dragging_scale {
                st.set_scale_from_x(x);
                return LRESULT(0);
            }

            let hit = st.hit_test(x, y);
            if hit != st.hover {
                let anim = st
                    .shared
                    .lock()
                    .map(|s| effective_animations(s.cfg.animations))
                    .unwrap_or(true);
                if let Some(old) = st.hover.clone() {
                    st.set_hover_target(&old, false, anim);
                }
                if let Some(new) = hit.clone() {
                    st.set_hover_target(&new, true, anim);
                }
                st.hover = hit;
                if anim {
                    st.kick_anim();
                }
                st.invalidate();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            st.tracking_mouse = false;
            let anim = st
                .shared
                .lock()
                .map(|s| effective_animations(s.cfg.animations))
                .unwrap_or(true);
            if let Some(old) = st.hover.take() {
                st.set_hover_target(&old, false, anim);
                if anim {
                    st.kick_anim();
                }
            }
            st.invalidate();
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hand = st
                .hover
                .as_ref()
                .and_then(|id| {
                    st.popover_hits
                        .iter()
                        .chain(st.hits.iter())
                        .find(|h| &h.id == id)
                })
                .map(|h| h.cursor_hand)
                .unwrap_or(false);
            let cur = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).unwrap_or_default();
            SetCursor(cur);
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let _ = SetCapture(hwnd);
            let eff = st.eff_scale();
            let x = ((lparam.0 & 0xFFFF) as i16) as f32 / eff;
            let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / eff;
            let hit = st.hit_test(x, y);
            if st.popover.is_some() && hit.is_none() {
                st.popover = None;
                st.invalidate();
            }
            if hit == Some(HitId::ScaleSlider) {
                st.dragging_scale = true;
                st.set_scale_from_x(x);
            }
            st.pressed = hit;
            st.invalidate();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            if st.dragging_scale {
                st.dragging_scale = false;
                st.pressed = None;
                st.invalidate();
                return LRESULT(0);
            }
            let eff = st.eff_scale();
            let x = ((lparam.0 & 0xFFFF) as i16) as f32 / eff;
            let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / eff;
            let hit = st.hit_test(x, y);
            let pressed = st.pressed.take();
            if let (Some(p), Some(h)) = (pressed, hit) {
                if p == h {
                    st.handle_click(h);
                }
            }
            st.invalidate();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            st.scroll_y = (st.scroll_y - delta * 0.4).clamp(0.0, st.max_scroll);
            st.invalidate();
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            st.anim_signal.stop();
            if let Some(cb) = st.on_close.take() {
                cb();
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn create_workstation_window(
    shared: Arc<Mutex<SharedAppState>>,
    on_close: Box<dyn Fn() + Send + Sync>,
) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: UI_CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hdc = GetDC(HWND::default());
        let dpi_x = GetDeviceCaps(hdc, LOGPIXELSX);
        ReleaseDC(HWND::default(), hdc);
        let dpi_scale = (dpi_x.max(96) as f32) / 96.0;

        let (theme, glass_mode, ui_font, ui_scale_pct) = shared
            .lock()
            .map(|s| (s.cfg.theme, s.cfg.glass_mode, s.cfg.ui_font.clone(), s.cfg.ui_scale))
            .unwrap_or((ThemeId::Wallpaper, true, "Segoe UI".to_string(), 100));
        let eff_scale = dpi_scale * (ui_scale_pct as f32 / 100.0);

        let style = WS_POPUP | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_VISIBLE;
        let ww = (DEFAULT_WIN_W * eff_scale).round() as i32;
        let wh = (DEFAULT_WIN_H * eff_scale).round() as i32;
        let sx = (GetSystemMetrics(SM_CXSCREEN) - ww) / 2;
        let sy = (GetSystemMetrics(SM_CYSCREEN) - wh) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            UI_CLASS_NAME,
            w!("Strafe"),
            style,
            sx.max(0),
            sy.max(0),
            ww,
            wh,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;

        apply_window_chrome(hwnd, theme, glass_mode);

        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let fonts = Fonts::new(&dwrite, &ui_font);
        let anim_signal = Arc::new(AnimSignal::new());

        let state = Box::new(WindowState {
            hwnd,
            shared,
            on_close: Some(on_close),
            _d2d: d2d,
            dwrite,
            rt: None,
            brush: None,
            fonts,
            pal: Palette::from_theme(theme, glass_mode),
            dpi_scale,
            ui_scale_pct,
            win_w: DEFAULT_WIN_W,
            win_h: DEFAULT_WIN_H,
            view: MainView::Profile,
            scroll_y: 0.0,
            max_scroll: 0.0,
            hover: None,
            pressed: None,
            mouse_x: 0.0,
            mouse_y: 0.0,
            tracking_mouse: false,
            popover: None,
            running_apps: Vec::new(),
            hits: Vec::new(),
            popover_hits: Vec::new(),
            dragging_scale: false,
            scale_track_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            anim_signal: Arc::clone(&anim_signal),
            last_frame: Instant::now(),
            hover_springs: HashMap::new(),
            switch_springs: HashMap::new(),
            key_springs: HashMap::new(),
        });

        let ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);

        // Background DwmFlush animation ticker
        let hwnd_usize = hwnd.0 as usize;
        thread::Builder::new()
            .name("strafe-anim".to_string())
            .spawn(move || {
                loop {
                    {
                        let mut g = anim_signal.state.lock().unwrap();
                        while !g.0 && !g.1 {
                            g = anim_signal.cv.wait(g).unwrap();
                        }
                        if g.1 {
                            break;
                        }
                    }
                    let _ = DwmFlush();
                    let h = HWND(hwnd_usize as *mut _);
                    if h.is_invalid() {
                        break;
                    }
                    let _ = PostMessageW(h, WM_APP_ANIM, WPARAM(0), LPARAM(0));
                }
            })
            .ok();

        // Warm wallpaper accent palette asynchronously so opening never blocks on WIC decode
        let wp_hwnd_usize = hwnd.0 as usize;
        crate::theme::preload_wallpaper_colors_async(move || {
            let _ = PostMessageW(
                HWND(wp_hwnd_usize as *mut _),
                WM_APP_THEME_READY,
                WPARAM(0),
                LPARAM(0),
            );
        });

        let _ = ShowWindow(hwnd, SW_SHOW);
        Some(hwnd)
    }
}
