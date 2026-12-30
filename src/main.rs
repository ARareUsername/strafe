#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod safety;
mod scancode;
mod theme;
mod tray;
mod ui;
mod win32_hook;

use config::AppConfig;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use theme::enable_per_monitor_dpi;
use tray::{TrayAction, TrayHandle};
use ui::{create_workstation_window, SharedAppState, WM_APP_SYNC};
use win32_hook::{HookEvent, HookRuntime};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, TranslateMessage, HWND_MESSAGE, MSG, WM_APP, WM_DESTROY,
    WNDCLASSW,
};

const WM_SHOW_UI: u32 = WM_APP + 200;
const WM_QUIT_APP: u32 = WM_APP + 201;

static COORD_HWND: AtomicUsize = AtomicUsize::new(0);
static UI_HWND: AtomicUsize = AtomicUsize::new(0);
static SHARED_STATE: OnceLock<Arc<Mutex<SharedAppState>>> = OnceLock::new();

fn notify_ui_sync() {
    let hwnd = HWND(UI_HWND.load(Ordering::Acquire) as *mut _);
    if !hwnd.is_invalid() {
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_SYNC, WPARAM(0), LPARAM(0));
        }
    }
}

fn post_coord(msg: u32) {
    let hwnd = HWND(COORD_HWND.load(Ordering::Acquire) as *mut _);
    if !hwnd.is_invalid() {
        unsafe {
            let _ = PostMessageW(hwnd, msg, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn coord_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SHOW_UI => {
            let existing = HWND(UI_HWND.load(Ordering::Acquire) as *mut _);
            if !existing.is_invalid() {
                let _ = SetForegroundWindow(existing);
            } else if let Some(shared) = SHARED_STATE.get() {
                let hook_on_close = shared.lock().ok().and_then(|s| s.hook.clone());
                let hook_on_open = hook_on_close.clone();
                if let Some(win) = create_workstation_window(
                    Arc::clone(shared),
                    Box::new(move || {
                        UI_HWND.store(0, Ordering::Release);
                        if let Some(hk) = &hook_on_close {
                            hk.set_ui_open(false);
                        }
                    }),
                ) {
                    UI_HWND.store(win.0 as usize, Ordering::Release);
                    if let Some(hk) = &hook_on_open {
                        hk.set_ui_open(true);
                    }
                }
            }
            LRESULT(0)
        }
        WM_QUIT_APP | WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe { enable_per_monitor_dpi() };

    let minimized = std::env::args().any(|a| a == "--minimized");
    let cfg = AppConfig::load_or_default();
    let initial_enabled = cfg.global_enabled;

    let state = Arc::new(Mutex::new(SharedAppState {
        cfg: cfg.clone(),
        selected_profile: 0,
        capturing_row: None,
        capturing_slot: 0,
        capturing_hotkey: false,
        status_toast: String::new(),
        hook: None,
        tray: None,
        on_quit: Some(Box::new(|| post_coord(WM_QUIT_APP))),
    }));
    let _ = SHARED_STATE.set(Arc::clone(&state));

    // Start low-level keyboard hook & foreground window watcher
    let hook_state = Arc::clone(&state);
    let hook = HookRuntime::start(
        &cfg,
        Arc::new(move |ev| {
            match ev {
                HookEvent::KeyCaptured(sc) => {
                    if let Ok(mut s) = hook_state.lock() {
                        if s.capturing_hotkey {
                            s.cfg.toggle_hotkey = sc;
                            s.capturing_hotkey = false;
                            let _ = s.cfg.save();
                            if let Some(hk) = &s.hook {
                                hk.update_config(&s.cfg);
                            }
                        } else if let Some(row) = s.capturing_row.take() {
                            let slot = s.capturing_slot;
                            let pidx = s.selected_profile;
                            if let Some(p) = s.cfg.profiles.get_mut(pidx) {
                                if let Some(m) = p.mappings.get_mut(row) {
                                    if slot == 0 {
                                        m.key_a = sc;
                                    } else {
                                        m.key_b = sc;
                                    }
                                    let _ = s.cfg.save();
                                    if let Some(hk) = &s.hook {
                                        hk.update_config(&s.cfg);
                                    }
                                }
                            }
                        }
                    }
                }
                HookEvent::CaptureCancelled => {
                    if let Ok(mut s) = hook_state.lock() {
                        s.capturing_row = None;
                        s.capturing_hotkey = false;
                    }
                }
                HookEvent::GlobalToggled(enabled) => {
                    let play_cue = if let Ok(mut s) = hook_state.lock() {
                        s.cfg.global_enabled = enabled;
                        if let Some(t) = &s.tray {
                            t.set_enabled(enabled);
                        }
                        let _ = s.cfg.save();
                        s.cfg.hotkey_audio_cue
                    } else {
                        false
                    };
                    if play_cue {
                        std::thread::spawn(move || unsafe {
                            let _ = windows::Win32::System::Diagnostics::Debug::Beep(
                                if enabled { 880 } else { 520 },
                                45,
                            );
                        });
                    }
                }
                HookEvent::ActiveExeChanged { .. }
                | HookEvent::TypingChanged(_)
                | HookEvent::LiveKeysChanged => {}
            }
            notify_ui_sync();
        }),
    );

    // Start system tray thread
    let tray_state = Arc::clone(&state);
    let tray = TrayHandle::start(
        initial_enabled,
        Arc::new(move |action| match action {
            TrayAction::ShowWindow => post_coord(WM_SHOW_UI),
            TrayAction::ToggleEnabled => {
                if let Ok(mut s) = tray_state.lock() {
                    let next = !s.cfg.global_enabled;
                    s.cfg.global_enabled = next;
                    if let Some(h) = &s.hook {
                        h.set_global_enabled(next);
                    }
                    if let Some(t) = &s.tray {
                        t.set_enabled(next);
                    }
                    let _ = s.cfg.save();
                }
                notify_ui_sync();
            }
            TrayAction::Quit => post_coord(WM_QUIT_APP),
        }),
    );

    if let Ok(mut s) = state.lock() {
        s.hook = Some(Arc::clone(&hook));
        s.tray = Some(tray);
    };

    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(coord_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: w!("StrafeCoordinator"),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let coord = CreateWindowExW(
            Default::default(),
            w!("StrafeCoordinator"),
            w!("StrafeCoordinator"),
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
        COORD_HWND.store(coord.0 as usize, Ordering::Release);

        if !minimized {
            post_coord(WM_SHOW_UI);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if let Ok(s) = state.lock() {
        if let Some(h) = &s.hook {
            h.stop();
        }
        if let Some(t) = &s.tray {
            t.stop();
        }
    };
}
