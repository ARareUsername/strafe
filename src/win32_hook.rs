//! Dedicated Win32 low-level keyboard hook & foreground window watcher thread (`windows` 0.58).

use crate::config::{AppConfig, Profile, SocdMode};
use crate::engine::{SocdEngine, SynthEvents};
use crate::scancode::{base_code, is_extended, EXTENDED_FLAG};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Instant;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    SetThreadPriority, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EnumWindows, GetForegroundWindow, GetMessageW,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, EVENT_SYSTEM_FOREGROUND, HHOOK,
    KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN,
    WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Marker placed on all synthetic `SendInput` events so the hook ignores them.
pub const STRAFE_EXTRA_INFO: usize = 0x5354_5241_4645;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum HookEvent {
    ActiveExeChanged { exe: String, profile_name: String },
    TypingChanged(bool),
    GlobalToggled(bool),
    KeyCaptured(u16),
    CaptureCancelled,
    LiveKeysChanged,
}

struct HookShared {
    profiles: Vec<Profile>,
    active_exe: String,
    active_profile_name: String,
    toggle_hotkey: u16,
    auto_pause_restricted: bool,
    engine: SocdEngine,
    on_event: Arc<dyn Fn(HookEvent) + Send + Sync>,
}

static HOOK_STATE: OnceLock<Arc<HookRuntime>> = OnceLock::new();

pub struct HookRuntime {
    pub global_enabled: AtomicBool,
    pub auto_paused: AtomicBool,
    pub capture_mode: AtomicBool,
    pub typing_active: AtomicBool,
    pub ui_open: AtomicBool,
    toggle_hotkey: AtomicU16,
    profile_enabled: AtomicBool,
    smart_typing_enabled: AtomicBool,
    mapped_std_mask: [AtomicU64; 2],
    mapped_ext_mask: [AtomicU64; 2],
    pub live_phys_mask: [AtomicU64; 2],
    pub live_out_mask: [AtomicU64; 2],
    pub live_ext_phys_mask: [AtomicU64; 2],
    pub live_ext_out_mask: [AtomicU64; 2],
    pub shutdown: AtomicBool,
    thread_id: AtomicU32,
    shared: Mutex<HookShared>,
}

impl HookRuntime {
    pub fn start(
        cfg: &AppConfig,
        on_event: Arc<dyn Fn(HookEvent) + Send + Sync>,
    ) -> Arc<Self> {
        let global_profile = cfg
            .profiles
            .iter()
            .find(|p| p.is_global())
            .cloned()
            .unwrap_or_else(Profile::default_global);

        let rt = Arc::new(Self {
            global_enabled: AtomicBool::new(cfg.global_enabled),
            auto_paused: AtomicBool::new(false),
            capture_mode: AtomicBool::new(false),
            typing_active: AtomicBool::new(false),
            ui_open: AtomicBool::new(false),
            toggle_hotkey: AtomicU16::new(cfg.toggle_hotkey),
            profile_enabled: AtomicBool::new(global_profile.enabled),
            smart_typing_enabled: AtomicBool::new(global_profile.smart_typing.enabled),
            mapped_std_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            mapped_ext_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            live_phys_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            live_out_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            live_ext_phys_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            live_ext_out_mask: [AtomicU64::new(0), AtomicU64::new(0)],
            shutdown: AtomicBool::new(false),
            thread_id: AtomicU32::new(0),
            shared: Mutex::new(HookShared {
                profiles: cfg.profiles.clone(),
                active_exe: String::new(),
                active_profile_name: global_profile.name.clone(),
                toggle_hotkey: cfg.toggle_hotkey,
                auto_pause_restricted: cfg.auto_pause_restricted,
                engine: SocdEngine::new(&global_profile),
                on_event,
            }),
        });
        rt.sync_fast_path(&global_profile, cfg.toggle_hotkey);

        let _ = HOOK_STATE.set(Arc::clone(&rt));
        let rt_thread = Arc::clone(&rt);

        thread::Builder::new()
            .name("strafe-hook".to_string())
            .spawn(move || unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let tid = GetCurrentThreadId();
                rt_thread.thread_id.store(tid, Ordering::Release);

                let hmod: HMODULE = GetModuleHandleW(None).unwrap_or_default();
                let kbd_hook: HHOOK =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0)
                        .unwrap_or_default();
                let win_hook: HWINEVENTHOOK = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    HMODULE::default(),
                    Some(foreground_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );

                // Resolve initial foreground window immediately.
                let fg = GetForegroundWindow();
                if !fg.is_invalid() {
                    handle_foreground_hwnd(fg);
                }

                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if !win_hook.is_invalid() {
                    let _ = UnhookWinEvent(win_hook);
                }
                if !kbd_hook.is_invalid() {
                    let _ = UnhookWindowsHookEx(kbd_hook);
                }
            })
            .expect("Failed to spawn hook thread");

        rt
    }

    pub fn set_ui_open(&self, open: bool) {
        self.ui_open.store(open, Ordering::Release);
        if !open {
            clear_mask(&self.live_phys_mask);
            clear_mask(&self.live_out_mask);
            clear_mask(&self.live_ext_phys_mask);
            clear_mask(&self.live_ext_out_mask);
        }
    }

    fn sync_fast_path(&self, profile: &Profile, toggle_hotkey: u16) {
        let (std_m, ext_m) = build_mapped_masks(profile);
        self.mapped_std_mask[0].store(std_m[0], Ordering::Release);
        self.mapped_std_mask[1].store(std_m[1], Ordering::Release);
        self.mapped_ext_mask[0].store(ext_m[0], Ordering::Release);
        self.mapped_ext_mask[1].store(ext_m[1], Ordering::Release);
        self.profile_enabled.store(profile.enabled, Ordering::Release);
        self.smart_typing_enabled
            .store(profile.smart_typing.enabled, Ordering::Release);
        self.toggle_hotkey.store(toggle_hotkey, Ordering::Release);
    }

    pub fn update_config(&self, cfg: &AppConfig) {
        self.global_enabled
            .store(cfg.global_enabled, Ordering::Release);
        let released = if let Ok(mut shared) = self.shared.lock() {
            shared.profiles = cfg.profiles.clone();
            shared.toggle_hotkey = cfg.toggle_hotkey;
            shared.auto_pause_restricted = cfg.auto_pause_restricted;
            let (matched, paused) = resolve_effective_profile(
                &shared.profiles,
                &shared.active_exe,
                shared.auto_pause_restricted,
            );
            self.auto_paused.store(paused, Ordering::Release);
            self.sync_fast_path(&matched, cfg.toggle_hotkey);
            shared.active_profile_name = matched.name.clone();
            let rel = shared.engine.set_profile(&matched);
            self.typing_active.store(false, Ordering::Release);
            rel
        } else {
            Vec::new()
        };
        send_synthetic_events(&released);
    }

    pub fn set_global_enabled(&self, enabled: bool) {
        self.global_enabled.store(enabled, Ordering::Release);
        if !enabled {
            let released = self
                .shared
                .lock()
                .map(|mut s| s.engine.release_all())
                .unwrap_or_default();
            self.typing_active.store(false, Ordering::Release);
            clear_mask(&self.live_out_mask);
            clear_mask(&self.live_phys_mask);
            clear_mask(&self.live_ext_out_mask);
            clear_mask(&self.live_ext_phys_mask);
            send_synthetic_events(&released);
        }
    }

    pub fn live_masks_snapshot(&self) -> ([u64; 2], [u64; 2], [u64; 2], [u64; 2]) {
        (
            [
                self.live_phys_mask[0].load(Ordering::Acquire),
                self.live_phys_mask[1].load(Ordering::Acquire),
            ],
            [
                self.live_out_mask[0].load(Ordering::Acquire),
                self.live_out_mask[1].load(Ordering::Acquire),
            ],
            [
                self.live_ext_phys_mask[0].load(Ordering::Acquire),
                self.live_ext_phys_mask[1].load(Ordering::Acquire),
            ],
            [
                self.live_ext_out_mask[0].load(Ordering::Acquire),
                self.live_ext_out_mask[1].load(Ordering::Acquire),
            ],
        )
    }

    #[allow(dead_code)]
    pub fn active_snapshot(&self) -> (String, String, bool) {
        if let Ok(s) = self.shared.lock() {
            (
                s.active_exe.clone(),
                s.active_profile_name.clone(),
                self.typing_active.load(Ordering::Acquire),
            )
        } else {
            (String::new(), "Global".to_string(), false)
        }
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::Release);
        let released = self
            .shared
            .lock()
            .map(|mut s| s.engine.release_all())
            .unwrap_or_default();
        send_synthetic_events(&released);

        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn select_profile(profiles: &[Profile], exe: &str) -> Profile {
    if !exe.is_empty() {
        if let Some(p) = profiles.iter().find(|p| {
            p.exe
                .as_deref()
                .map(|e| e.eq_ignore_ascii_case(exe))
                .unwrap_or(false)
        }) {
            return p.clone();
        }
    }
    profiles
        .iter()
        .find(|p| p.is_global())
        .cloned()
        .unwrap_or_else(Profile::default_global)
}

fn resolve_effective_profile(
    profiles: &[Profile],
    exe: &str,
    auto_pause_restricted: bool,
) -> (Profile, bool) {
    let has_dedicated_enabled = !exe.is_empty()
        && profiles.iter().any(|p| {
            p.enabled
                && p.exe
                    .as_deref()
                    .map(|e| e.eq_ignore_ascii_case(exe))
                    .unwrap_or(false)
        });
    let mut profile = select_profile(profiles, exe);
    if auto_pause_restricted && !exe.is_empty() && !has_dedicated_enabled {
        if let Some(w) = crate::safety::check_game_safety(exe) {
            if w.level == crate::safety::SafetyLevel::Restricted {
                profile.enabled = false;
                return (profile, true);
            }
        }
    }
    (profile, false)
}

fn clear_mask(masks: &[AtomicU64; 2]) {
    masks[0].store(0, Ordering::Release);
    masks[1].store(0, Ordering::Release);
}

fn set_key_bit(masks: &[AtomicU64; 2], bc: u16, on: bool) {
    if bc < 128 {
        let word = (bc >> 6) as usize;
        let bit = 1u64 << (bc & 63);
        if on {
            masks[word].fetch_or(bit, Ordering::Release);
        } else {
            masks[word].fetch_and(!bit, Ordering::Release);
        }
    }
}

fn build_mapped_masks(profile: &Profile) -> ([u64; 2], [u64; 2]) {
    let mut std_m = [0u64; 2];
    let mut ext_m = [0u64; 2];
    let mut set_sc = |sc: u16| {
        let bc = base_code(sc);
        if bc < 128 {
            let word = (bc >> 6) as usize;
            let bit = 1u64 << (bc & 63);
            if is_extended(sc) {
                ext_m[word] |= bit;
            } else {
                std_m[word] |= bit;
            }
        }
    };
    for m in &profile.mappings {
        set_sc(m.key_a);
        if m.mode != SocdMode::Remap {
            set_sc(m.key_b);
        }
    }
    (std_m, ext_m)
}

pub fn mask_has_key(sc: u16, std_mask: [u64; 2], ext_mask: [u64; 2]) -> bool {
    let bc = base_code(sc);
    if bc >= 128 {
        return false;
    }
    let word = (bc >> 6) as usize;
    let bit = 1u64 << (bc & 63);
    let m = if is_extended(sc) { ext_mask } else { std_mask };
    (m[word] & bit) != 0
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(rt) = HOOK_STATE.get() {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if kb.dwExtraInfo != STRAFE_EXTRA_INFO {
                let msg = wparam.0 as u32;
                let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                if is_down || is_up {
                    let extended = (kb.flags & LLKHF_EXTENDED) != Default::default();
                    let sc: u16 = (kb.scanCode as u16) | if extended { EXTENDED_FLAG } else { 0 };
                    let bc = base_code(sc);
                    let ui_open = rt.ui_open.load(Ordering::Relaxed);
                    let track_live = ui_open && bc < 128;

                    // Capture mode: grab the next key-down for keybinding UI.
                    // Never hold `rt.shared` lock while invoking `on_event` (avoids re-entrant deadlock).
                    if is_down && rt.capture_mode.swap(false, Ordering::AcqRel) {
                        let cb = rt.shared.lock().ok().map(|s| Arc::clone(&s.on_event));
                        if let Some(cb) = cb {
                            if sc == crate::scancode::SC_ESC {
                                cb(HookEvent::CaptureCancelled);
                            } else {
                                cb(HookEvent::KeyCaptured(sc));
                            }
                        }
                        return LRESULT(1);
                    }

                    // Lock-free fast path for unmapped or paused keys when UI is closed.
                    let is_toggle_key =
                        is_down && sc != 0 && sc == rt.toggle_hotkey.load(Ordering::Relaxed);
                    if !is_toggle_key && !ui_open {
                        if !rt.global_enabled.load(Ordering::Relaxed)
                            || !rt.profile_enabled.load(Ordering::Relaxed)
                        {
                            return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
                        }
                        if !rt.smart_typing_enabled.load(Ordering::Relaxed) && bc < 128 {
                            let sm = [
                                rt.mapped_std_mask[0].load(Ordering::Relaxed),
                                rt.mapped_std_mask[1].load(Ordering::Relaxed),
                            ];
                            let em = [
                                rt.mapped_ext_mask[0].load(Ordering::Relaxed),
                                rt.mapped_ext_mask[1].load(Ordering::Relaxed),
                            ];
                            if !mask_has_key(sc, sm, em) {
                                return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
                            }
                        }
                    }

                    // Track live physical key state for the Keycap Stage only while UI is open.
                    if track_live {
                        let mask = if is_extended(sc) {
                            &rt.live_ext_phys_mask
                        } else {
                            &rt.live_phys_mask
                        };
                        set_key_bit(mask, bc, is_down);
                    }

                    // Global pause/resume hotkey check & engine update.
                    let mut is_hotkey = false;
                    let mut toggled_to = false;
                    let mut released = Vec::new();
                    let mut suppress = false;
                    let mut synth = SynthEvents::new();
                    let mut typing_event: Option<bool> = None;
                    let mut live_changed = false;
                    let mut cb_opt = None;

                    if let Ok(mut shared) = rt.shared.lock() {
                        if is_down && sc != 0 && sc == shared.toggle_hotkey {
                            is_hotkey = true;
                            let prev = rt.global_enabled.load(Ordering::Acquire);
                            toggled_to = !prev;
                            rt.global_enabled.store(toggled_to, Ordering::Release);
                            if !toggled_to {
                                released = shared.engine.release_all();
                                rt.typing_active.store(false, Ordering::Release);
                                clear_mask(&rt.live_out_mask);
                                clear_mask(&rt.live_ext_out_mask);
                            }
                            cb_opt = Some(Arc::clone(&shared.on_event));
                        } else if rt.global_enabled.load(Ordering::Acquire) {
                            let decision = shared.engine.process_key(sc, is_down, Instant::now());
                            let typing_now = shared.engine.is_typing_mode();
                            let prev_typing = rt.typing_active.swap(typing_now, Ordering::AcqRel);
                            if prev_typing != typing_now {
                                typing_event = Some(typing_now);
                            }
                            if !decision.synthetic_events.is_empty() {
                                if ui_open {
                                    for &(esc, edown) in decision.synthetic_events.as_slice() {
                                        let ebc = base_code(esc);
                                        if ebc < 128 {
                                            let mask = if is_extended(esc) {
                                                &rt.live_ext_out_mask
                                            } else {
                                                &rt.live_out_mask
                                            };
                                            set_key_bit(mask, ebc, edown);
                                        }
                                    }
                                }
                                synth = decision.synthetic_events;
                            }
                            if track_live {
                                let mask = if is_extended(sc) {
                                    &rt.live_ext_out_mask
                                } else {
                                    &rt.live_out_mask
                                };
                                if is_down && !decision.suppress_original {
                                    set_key_bit(mask, bc, true);
                                } else if !is_down || decision.suppress_original {
                                    set_key_bit(mask, bc, false);
                                }
                                live_changed = true;
                            }
                            suppress = decision.suppress_original;
                            if typing_event.is_some() || live_changed {
                                cb_opt = Some(Arc::clone(&shared.on_event));
                            }
                        } else if track_live {
                            let mask = if is_extended(sc) {
                                &rt.live_ext_out_mask
                            } else {
                                &rt.live_out_mask
                            };
                            set_key_bit(mask, bc, is_down);
                            live_changed = true;
                            cb_opt = Some(Arc::clone(&shared.on_event));
                        }
                    }

                    // Perform all `SendInput` calls and callbacks AFTER releasing `rt.shared` lock.
                    if is_hotkey {
                        if !released.is_empty() {
                            send_synthetic_events(&released);
                        }
                        if let Some(cb) = cb_opt {
                            cb(HookEvent::GlobalToggled(toggled_to));
                        }
                        return LRESULT(1);
                    }
                    if !synth.is_empty() {
                        send_synthetic_events(synth.as_slice());
                    }
                    if let Some(cb) = cb_opt {
                        if let Some(t) = typing_event {
                            cb(HookEvent::TypingChanged(t));
                        }
                        if live_changed {
                            cb(HookEvent::LiveKeysChanged);
                        }
                    }
                    if suppress {
                        return LRESULT(1);
                    }
                }
            }
        }
    }

    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

unsafe extern "system" fn foreground_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if !hwnd.is_invalid() {
        handle_foreground_hwnd(hwnd);
    }
}

unsafe fn handle_foreground_hwnd(hwnd: HWND) {
    let Some(rt) = HOOK_STATE.get() else {
        return;
    };
    let Some(exe) = exe_name_for_hwnd(hwnd) else {
        return;
    };

    let (released, notify) = if let Ok(mut shared) = rt.shared.lock() {
        if shared.active_exe.eq_ignore_ascii_case(&exe) {
            return;
        }
        shared.active_exe = exe.clone();
        let (profile, paused) =
            resolve_effective_profile(&shared.profiles, &exe, shared.auto_pause_restricted);
        rt.auto_paused.store(paused, Ordering::Release);
        rt.sync_fast_path(&profile, shared.toggle_hotkey);
        let profile_name = profile.name.clone();
        shared.active_profile_name = profile_name.clone();
        let rel = shared.engine.set_profile(&profile);
        rt.typing_active.store(false, Ordering::Release);
        (rel, Some((Arc::clone(&shared.on_event), profile_name)))
    } else {
        (Vec::new(), None)
    };

    if !released.is_empty() {
        send_synthetic_events(&released);
    }
    if let Some((cb, profile_name)) = notify {
        cb(HookEvent::ActiveExeChanged { exe, profile_name });
    }
}

fn make_key_input(sc: u16, is_down: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if is_extended(sc) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !is_down {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: base_code(sc),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: STRAFE_EXTRA_INFO,
            },
        },
    }
}

fn send_synthetic_events(events: &[(u16, bool)]) {
    if events.is_empty() {
        return;
    }
    if events.len() <= 4 {
        let mut stack = [INPUT::default(); 4];
        for (i, &(sc, is_down)) in events.iter().enumerate() {
            stack[i] = make_key_input(sc, is_down);
        }
        unsafe {
            let _ = SendInput(&stack[..events.len()], size_of::<INPUT>() as i32);
        }
        return;
    }
    let inputs: Vec<INPUT> = events.iter().map(|&(sc, d)| make_key_input(sc, d)).collect();
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

unsafe fn exe_name_for_hwnd(hwnd: HWND) -> Option<String> {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        hproc,
        PROCESS_NAME_WIN32,
        PWSTR(buf.as_mut_ptr()),
        &mut len,
    )
    .is_ok();
    let _ = CloseHandle(hproc);
    if !ok || len == 0 {
        return None;
    }
    let full = OsString::from_wide(&buf[..len as usize])
        .to_string_lossy()
        .into_owned();
    full.rsplit(['\\', '/']).next().map(|s| s.to_string())
}

/// Enumerates visible top-level window executable names for the profile picker.
pub fn list_running_exes() -> Vec<String> {
    const EXCLUDED: &[&str] = &[
        "explorer.exe",
        "textinputhost.exe",
        "applicationframehost.exe",
        "shellexperiencehost.exe",
        "startmenuexperiencehost.exe",
        "searchhost.exe",
        "systemsettings.exe",
        "taskmgr.exe",
        "widgets.exe",
        "lockapp.exe",
        "svchost.exe",
        "dwm.exe",
        "conhost.exe",
        "strafe.exe",
        "runtimebroker.exe",
    ];

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
            if let Some(exe) = exe_name_for_hwnd(hwnd) {
                let lower = exe.to_ascii_lowercase();
                if !EXCLUDED.iter().any(|&ex| ex == lower) {
                    let set = &mut *(lparam.0 as *mut BTreeSet<String>);
                    set.insert(exe);
                }
            }
        }
        BOOL(1)
    }

    let mut set: BTreeSet<String> = BTreeSet::new();
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut set as *mut BTreeSet<String> as isize));
    }
    set.into_iter().collect()
}

/// Native Windows file dialog to pick a game `.exe`.
pub fn browse_exe_dialog(owner: HWND) -> Option<String> {
    let mut file_buf = [0u16; 520];
    let filter: Vec<u16> = "Executables (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let full = String::from_utf16_lossy(&file_buf[..end]);
            return full.rsplit(['\\', '/']).next().map(|s| s.to_string());
        }
    }
    None
}

/// Enables or disables starting Strafe minimized to tray on Windows login.
pub fn set_start_with_windows(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            0,
            KEY_WRITE,
            &mut hkey,
        );
        if status.is_err() {
            return Err(format!("RegOpenKeyExW failed: {:?}", status));
        }

        let result = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" --minimized\0", exe.display());
            let wide: Vec<u16> = cmd.encode_utf16().collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let s = RegSetValueExW(hkey, w!("Strafe"), 0, REG_SZ, Some(bytes));
            if s.is_err() {
                Err(format!("RegSetValueExW failed: {:?}", s))
            } else {
                Ok(())
            }
        } else {
            let _ = RegDeleteValueW(hkey, w!("Strafe"));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scancode::{SC_A, SC_DOWN, SC_LEFT, SC_RIGHT, SC_UP};

    #[test]
    fn extended_arrow_keys_track_in_128bit_mask() {
        let std_mask = [AtomicU64::new(0), AtomicU64::new(0)];
        let ext_mask = [AtomicU64::new(0), AtomicU64::new(0)];

        for &sc in &[SC_UP, SC_DOWN, SC_LEFT, SC_RIGHT] {
            set_key_bit(&ext_mask, base_code(sc), true);
        }
        set_key_bit(&std_mask, base_code(SC_A), true);

        let sm = [
            std_mask[0].load(Ordering::Acquire),
            std_mask[1].load(Ordering::Acquire),
        ];
        let em = [
            ext_mask[0].load(Ordering::Acquire),
            ext_mask[1].load(Ordering::Acquire),
        ];

        assert!(mask_has_key(SC_UP, sm, em));
        assert!(mask_has_key(SC_DOWN, sm, em));
        assert!(mask_has_key(SC_LEFT, sm, em));
        assert!(mask_has_key(SC_RIGHT, sm, em));
        assert!(mask_has_key(SC_A, sm, em));
        assert!(!mask_has_key(SC_UP, em, sm));
    }

    #[test]
    fn build_mapped_masks_handles_socd_arrows_and_remap() {
        use crate::config::KeyMapping;
        use crate::scancode::SC_D;

        let mut p = Profile::default_global();
        p.mappings = vec![
            KeyMapping {
                mode: SocdMode::Opposite,
                key_a: SC_LEFT,
                key_b: SC_RIGHT,
            },
            KeyMapping {
                mode: SocdMode::Remap,
                key_a: SC_A,
                key_b: SC_D,
            },
        ];
        let (sm, em) = build_mapped_masks(&p);
        assert!(mask_has_key(SC_LEFT, sm, em));
        assert!(mask_has_key(SC_RIGHT, sm, em));
        assert!(mask_has_key(SC_A, sm, em));
        assert!(!mask_has_key(SC_D, sm, em));
        assert!(!mask_has_key(SC_UP, sm, em));
    }
}
