//! Minimal pure-Win32 system tray icon (`Shell_NotifyIconW`, `windows` 0.58).

use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON,
    HWND_MESSAGE, ICONINFO, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAYICON: u32 = WM_APP + 42;
const WM_UPDATE_ICON: u32 = WM_APP + 43;
const CMD_OPEN: usize = 1001;
const CMD_TOGGLE: usize = 1002;
const CMD_QUIT: usize = 1003;

#[derive(Debug, Clone, Copy)]
pub enum TrayAction {
    ShowWindow,
    ToggleEnabled,
    Quit,
}

static TRAY_STATE: OnceLock<Arc<TrayState>> = OnceLock::new();

struct TrayState {
    hwnd: AtomicUsize,
    enabled: AtomicBool,
    on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
}

pub struct TrayHandle {
    state: Arc<TrayState>,
}

impl TrayHandle {
    pub fn start(
        initial_enabled: bool,
        on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
    ) -> Self {
        let state = Arc::new(TrayState {
            hwnd: AtomicUsize::new(0),
            enabled: AtomicBool::new(initial_enabled),
            on_action,
        });
        let _ = TRAY_STATE.set(Arc::clone(&state));
        let st = Arc::clone(&state);

        thread::Builder::new()
            .name("strafe-tray".to_string())
            .spawn(move || unsafe {
                let class_name: PCWSTR = w!("StrafeTrayClass");
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: hinst.into(),
                    lpszClassName: class_name,
                    ..zeroed()
                };
                RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    Default::default(),
                    class_name,
                    class_name,
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    hinst,
                    None,
                )
                .unwrap_or_default();
                if hwnd.is_invalid() {
                    return;
                }
                st.hwnd.store(hwnd.0 as usize, Ordering::Release);

                let icon = make_badge_icon(st.enabled.load(Ordering::Acquire));
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                nid.uCallbackMessage = WM_TRAYICON;
                nid.hIcon = icon;
                write_tip(&mut nid, st.enabled.load(Ordering::Acquire));
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);

                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if !icon.is_invalid() {
                    let _ = DestroyIcon(icon);
                }
            })
            .expect("Failed to spawn tray thread");

        Self { state }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Release);
        let hwnd = HWND(self.state.hwnd.load(Ordering::Acquire) as *mut _);
        if !hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(hwnd, WM_UPDATE_ICON, WPARAM(enabled as usize), LPARAM(0));
            }
        }
    }

    pub fn stop(&self) {
        let hwnd = HWND(self.state.hwnd.load(Ordering::Acquire) as *mut _);
        if !hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn write_tip(nid: &mut NOTIFYICONDATAW, enabled: bool) {
    let text = if enabled {
        "Strafe — Active\0"
    } else {
        "Strafe — Paused\0"
    };
    for (i, ch) in text.encode_utf16().enumerate().take(nid.szTip.len()) {
        nid.szTip[i] = ch;
    }
}

unsafe fn make_badge_icon(enabled: bool) -> HICON {
    // Crisp 16x16 opposing-chevron mark in BGRA:
    // Left chevron (<) muted slate #706C66; right chevron (>) muted industrial yellow #E5B82E when active.
    let (lb, lg, lr) = (0x66u8, 0x6Cu8, 0x70u8);
    let (rb, rg, rr) = if enabled {
        (0x2Eu8, 0xB8u8, 0xE5u8)
    } else {
        (0x66u8, 0x6Cu8, 0x70u8)
    };
    let mut pixels = [0u8; 16 * 16 * 4];
    for y in 0..16i32 {
        for x in 0..16i32 {
            let idx = ((y * 16 + x) * 4) as usize;
            let dy = (y - 7).abs();
            if dy > 6 {
                continue;
            }
            // Left chevron (<): outer tip at x=1, inner tip at x=4, ends at x=6
            let lx_outer = 1 + dy;
            let lx_inner = 4 + dy;
            let in_left = x <= 6 && x >= lx_outer && x < lx_inner;
            // Right chevron (>): outer tip at x=14, inner tip at x=11, ends at x=9
            let rx_outer = 14 - dy;
            let rx_inner = 11 - dy;
            let in_right = x >= 9 && x <= rx_outer && x > rx_inner;
            if in_left {
                pixels[idx] = lb;
                pixels[idx + 1] = lg;
                pixels[idx + 2] = lr;
                pixels[idx + 3] = 255;
            } else if in_right {
                pixels[idx] = rb;
                pixels[idx + 1] = rg;
                pixels[idx + 2] = rr;
                pixels[idx + 3] = 255;
            }
        }
    }
    let hbm_color = CreateBitmap(16, 16, 1, 32, Some(pixels.as_ptr() as *const _));
    let mask = [0u8; 16 * 2];
    let hbm_mask = CreateBitmap(16, 16, 1, 1, Some(mask.as_ptr() as *const _));
    let info = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let icon = CreateIconIndirect(&info).unwrap_or_default();
    let _ = DeleteObject(hbm_color);
    let _ = DeleteObject(hbm_mask);
    icon
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let event = lparam.0 as u32;
            if let Some(st) = TRAY_STATE.get() {
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    (st.on_action)(TrayAction::ShowWindow);
                } else if event == WM_RBUTTONUP {
                    if let Ok(menu) = CreatePopupMenu() {
                        let toggle_s = if st.enabled.load(Ordering::Acquire) {
                            w!("Pause SOCD")
                        } else {
                            w!("Resume SOCD")
                        };
                        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, w!("Open Strafe"));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE, toggle_s);
                        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));

                        let mut pt: POINT = zeroed();
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            None,
                        );
                        let _ = DestroyMenu(menu);

                        match cmd.0 as usize {
                            CMD_OPEN => (st.on_action)(TrayAction::ShowWindow),
                            CMD_TOGGLE => (st.on_action)(TrayAction::ToggleEnabled),
                            CMD_QUIT => (st.on_action)(TrayAction::Quit),
                            _ => {}
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_UPDATE_ICON => {
            let enabled = wparam.0 != 0;
            let icon = make_badge_icon(enabled);
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_TIP;
            nid.hIcon = icon;
            write_tip(&mut nid, enabled);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            if !icon.is_invalid() {
                let _ = DestroyIcon(icon);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
