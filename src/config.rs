//! Application configuration, SOCD modes, and Hitboxer `settings.socd` importer.

use crate::scancode::{SC_A, SC_BACKSPACE, SC_D, SC_ENTER, SC_ESC, SC_S, SC_T, SC_W, SC_Y};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeId {
    Wallpaper,
    #[serde(alias = "DarkDolch")]
    Dark,
    #[serde(alias = "Beige9009")]
    Light,
    #[serde(alias = "SwissDark")]
    Oled,
}

impl Default for ThemeId {
    fn default() -> Self {
        ThemeId::Wallpaper
    }
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Wallpaper,
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::Oled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeId::Wallpaper => "Wallpaper",
            ThemeId::Dark => "Dark",
            ThemeId::Light => "Light",
            ThemeId::Oled => "OLED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocdMode {
    Opposite,
    Neutral,
    OppositeNoRepress,
    FirstWin,
    PriorityA,
    Remap,
}

impl SocdMode {
    pub const LABELS: [&'static str; 6] = [
        "Opposite",
        "Neutral",
        "No Repress",
        "First Win",
        "Priority A",
        "Remap",
    ];

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => SocdMode::Neutral,
            2 => SocdMode::OppositeNoRepress,
            3 => SocdMode::FirstWin,
            4 => SocdMode::PriorityA,
            5 => SocdMode::Remap,
            _ => SocdMode::Opposite,
        }
    }

    pub fn to_index(self) -> usize {
        match self {
            SocdMode::Opposite => 0,
            SocdMode::Neutral => 1,
            SocdMode::OppositeNoRepress => 2,
            SocdMode::FirstWin => 3,
            SocdMode::PriorityA => 4,
            SocdMode::Remap => 5,
        }
    }

    pub const DESCRIPTIONS: [&'static str; 6] = [
        "Last pressed key wins; releasing represses the other",
        "Holding both keys cancels both (tournament legal)",
        "Last key wins; releasing does not repress the first",
        "First held key keeps priority until released",
        "Key A always overrides Key B while held",
        "Remaps Key A directly to Key B",
    ];

    pub fn label(self) -> &'static str {
        Self::LABELS[self.to_index()]
    }

    pub fn description(self) -> &'static str {
        Self::DESCRIPTIONS[self.to_index()]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMapping {
    pub mode: SocdMode,
    pub key_a: u16,
    pub key_b: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartTypingConfig {
    pub enabled: bool,
    pub right_hand_trigger: bool,
    pub chat_open_scancodes: Vec<u16>,
    pub chat_close_scancodes: Vec<u16>,
    pub hold_resume_ms: u64,
    pub idle_resume_ms: u64,
}

impl Default for SmartTypingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            right_hand_trigger: true,
            chat_open_scancodes: vec![SC_ENTER, SC_T, SC_Y, SC_BACKSPACE],
            chat_close_scancodes: vec![SC_ENTER, SC_ESC],
            hold_resume_ms: 200,
            idle_resume_ms: 1500,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub exe: Option<String>,
    pub enabled: bool,
    pub custom_name: bool,
    pub mappings: Vec<KeyMapping>,
    pub smart_typing: SmartTypingConfig,
}

impl Default for Profile {
    fn default() -> Self {
        Self::default_global()
    }
}

impl Profile {
    pub fn default_global() -> Self {
        Self {
            name: "Global".to_string(),
            exe: None,
            enabled: true,
            custom_name: false,
            mappings: vec![
                KeyMapping {
                    mode: SocdMode::Opposite,
                    key_a: SC_W,
                    key_b: SC_S,
                },
                KeyMapping {
                    mode: SocdMode::Opposite,
                    key_a: SC_A,
                    key_b: SC_D,
                },
            ],
            smart_typing: SmartTypingConfig::default(),
        }
    }

    pub fn is_global(&self) -> bool {
        self.exe.is_none()
    }

    pub fn display_name(&self) -> String {
        if self.custom_name && !self.name.trim().is_empty() {
            self.name.clone()
        } else {
            clean_profile_display_name(&self.name, self.exe.as_deref())
        }
    }

    pub fn reset_defaults(&mut self) {
        let mode = match self.exe.as_deref() {
            Some(exe)
                if exe.eq_ignore_ascii_case("streetfighter6.exe")
                    || exe.eq_ignore_ascii_case("2xko.exe") =>
            {
                SocdMode::Neutral
            }
            _ => SocdMode::Opposite,
        };
        self.mappings = vec![
            KeyMapping {
                mode,
                key_a: SC_W,
                key_b: SC_S,
            },
            KeyMapping {
                mode,
                key_a: SC_A,
                key_b: SC_D,
            },
        ];
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeId,
    pub glass_mode: bool,
    pub ui_font: String,
    pub ui_scale: u16,
    pub animations: bool,
    pub close_to_tray: bool,
    pub start_with_windows: bool,
    pub global_enabled: bool,
    pub auto_pause_restricted: bool,
    pub hotkey_audio_cue: bool,
    pub toggle_hotkey: u16,
    pub profiles: Vec<Profile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Wallpaper,
            glass_mode: true,
            ui_font: "Segoe UI".to_string(),
            ui_scale: 100,
            animations: true,
            close_to_tray: true,
            start_with_windows: false,
            global_enabled: true,
            auto_pause_restricted: true,
            hotkey_audio_cue: true,
            toggle_hotkey: 0,
            profiles: vec![Profile::default_global()],
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join("config.toml");
                if candidate.exists() || is_dir_writable(dir) {
                    return candidate;
                }
            }
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("Strafe");
            let _ = fs::create_dir_all(&dir);
            return dir.join("config.toml");
        }
        PathBuf::from("config.toml")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = toml::from_str::<AppConfig>(&content) {
                cfg.ui_scale = cfg.ui_scale.clamp(85, 130);
                let mut seen_global = false;
                cfg.profiles.retain(|p| {
                    if p.exe.is_none() {
                        if seen_global {
                            false
                        } else {
                            seen_global = true;
                            true
                        }
                    } else {
                        true
                    }
                });
                if cfg.profiles.is_empty() {
                    cfg.profiles.push(Profile::default_global());
                }
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        let text = toml::to_string_pretty(self).map_err(|e| format!("Serialize error: {e}"))?;
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, text).map_err(|e| format!("Write error: {e}"))
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(".strafe_write_probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

/// Parses Hitboxer's `settings.socd` format into Strafe profiles.
#[allow(dead_code)]
pub fn import_hitboxer_file(path: &Path) -> Result<Vec<Profile>, String> {
    let content =
        fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    parse_hitboxer_str(&content)
}

pub fn parse_hitboxer_str(content: &str) -> Result<Vec<Profile>, String> {
    let mut profiles = Vec::new();
    let mut in_profile = false;
    let mut program: Option<String> = None;
    let mut mappings: Vec<KeyMapping> = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "PROFILE_START" {
            in_profile = true;
            program = None;
            mappings.clear();
            continue;
        }
        if line == "PROFILE_END" {
            if in_profile {
                if let Some(prog) = program.take() {
                    let is_global = prog.eq_ignore_ascii_case("Hitboxer Global");
                    if !is_global {
                        let lower = prog.to_ascii_lowercase();
                        let is_fighter = lower.contains("tekken")
                            || lower.contains("polaris")
                            || lower.contains("streetfighter")
                            || lower.contains("2xko");
                        let mut smart_typing = SmartTypingConfig::default();
                        if is_fighter {
                            smart_typing.enabled = false;
                        }
                        profiles.push(Profile {
                            name: prog.trim_end_matches(".exe").to_string(),
                            exe: Some(prog),
                            enabled: true,
                            custom_name: false,
                            mappings: std::mem::take(&mut mappings),
                            smart_typing,
                        });
                    }
                }
            }
            in_profile = false;
            continue;
        }
        if !in_profile {
            continue;
        }
        if let Some(rest) = line.strip_prefix("program:") {
            program = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("mapping:") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() == 3 {
                let mode = match parts[0].to_ascii_uppercase().as_str() {
                    "OPPOSITE" => SocdMode::Opposite,
                    "NEUTRAL" => SocdMode::Neutral,
                    "REMAP" => SocdMode::Remap,
                    "OPPOSITE_NO_REPRESS" | "OPPOSITE_WITH_NO_REPRESSES" => {
                        SocdMode::OppositeNoRepress
                    }
                    _ => continue,
                };
                if let (Ok(key_a), Ok(key_b)) = (parts[1].parse::<u16>(), parts[2].parse::<u16>()) {
                    mappings.push(KeyMapping { mode, key_a, key_b });
                }
            }
        }
    }

    Ok(profiles)
}

pub fn clean_profile_display_name(name: &str, exe: Option<&str>) -> String {
    if let Some(exe_name) = exe {
        match exe_name.to_ascii_lowercase().as_str() {
            "polaris-win64-shipping.exe" | "tekken 8.exe" => return "Tekken 8".to_string(),
            "javaw.exe" | "java.exe" => return "Minecraft".to_string(),
            "r5apex.exe" | "r5apex_dx12.exe" => return "Apex Legends".to_string(),
            "rainbowsix.exe" => return "Rainbow Six".to_string(),
            "huntgame.exe" => return "Hunt: Showdown".to_string(),
            "valorant-win64-shipping.exe" | "valorant.exe" => return "VALORANT".to_string(),
            "fortniteclient-win64-shipping.exe" => return "Fortnite".to_string(),
            "streetfighter6.exe" => return "Street Fighter 6".to_string(),
            "cs2.exe" => return "Counter-Strike 2".to_string(),
            "deadlock.exe" => return "Deadlock".to_string(),
            "escapefromtarkov.exe" | "escapefromtarkovbe.exe" => return "Tarkov".to_string(),
            "2xko.exe" => return "2XKO".to_string(),
            _ => {}
        }
    }

    let mut cleaned = name.to_string();
    for suffix in [
        ".exe",
        "-win64-shipping",
        "-win64",
        "client",
        "_dx12",
        "_x64",
    ] {
        let lower = cleaned.to_ascii_lowercase();
        if let Some(pos) = lower.find(suffix) {
            cleaned.replace_range(pos..pos + suffix.len(), "");
        }
    }

    let collapsed = cleaned
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    if collapsed.is_empty() {
        name.to_string()
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hitboxer_settings_socd() {
        let sample = r#"
# comment
close_to_tray: false
PROFILE_START
program: Hitboxer Global
platform: WINDOWS
PROFILE_END
PROFILE_START
program: RainbowSix.exe
platform: WINDOWS
mapping: OPPOSITE 17 31
mapping: NEUTRAL 30 32
PROFILE_END
PROFILE_START
program: TEKKEN 8.exe
platform: WINDOWS
mapping: OPPOSITE 17 31
mapping: OPPOSITE_NO_REPRESS 30 32
PROFILE_END
"#;
        let profiles = parse_hitboxer_str(sample).expect("parse ok");
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].exe.as_deref(), Some("RainbowSix.exe"));
        assert!(profiles[0].smart_typing.enabled);
        assert_eq!(profiles[0].mappings.len(), 2);
        assert_eq!(profiles[0].mappings[1].mode, SocdMode::Neutral);

        assert_eq!(profiles[1].exe.as_deref(), Some("TEKKEN 8.exe"));
        assert!(!profiles[1].smart_typing.enabled);
        assert_eq!(profiles[1].mappings[1].mode, SocdMode::OppositeNoRepress);
    }

    #[test]
    fn app_config_defaults() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.theme, ThemeId::Wallpaper);
        assert!(cfg.glass_mode);
        assert_eq!(cfg.ui_font, "Segoe UI");
        assert_eq!(cfg.ui_scale, 100);
        assert!(cfg.animations);
        assert_eq!(cfg.toggle_hotkey, 0);
        assert!(cfg.auto_pause_restricted);
        assert!(cfg.hotkey_audio_cue);
        assert!(cfg.close_to_tray);
    }

    #[test]
    fn clean_profile_display_name_maps_and_strips() {
        assert_eq!(
            clean_profile_display_name("Polaris-Win64-Shipping", Some("Polaris-Win64-Shipping.exe")),
            "Tekken 8"
        );
        assert_eq!(
            clean_profile_display_name("javaw", Some("javaw.exe")),
            "Minecraft"
        );
        assert_eq!(
            clean_profile_display_name("r5apex_dx12.exe", Some("r5apex_dx12.exe")),
            "Apex Legends"
        );
        assert_eq!(
            clean_profile_display_name("MyGameClient-Win64-Shipping.exe", Some("MyGame.exe")),
            "MyGame"
        );
        assert_eq!(
            clean_profile_display_name("some_game-dx12_x64", None),
            "some game dx12"
        );
        assert_eq!(clean_profile_display_name(".exe", None), ".exe");
    }
}
