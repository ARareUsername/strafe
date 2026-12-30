//! Built-in game SOCD safety warnings database.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyLevel {
    /// Explicitly banned or high ban risk with software SOCD hooks.
    Restricted,
    /// Allowed in some contexts, but anti-cheat/tournament caveats apply.
    Caution,
    /// Fighting game rules typically require Neutral SOCD rather than Last-Win.
    NeutralRequired,
}

#[derive(Debug, Clone)]
pub struct GameSafetyWarning {
    pub level: SafetyLevel,
    pub title: &'static str,
    pub message: &'static str,
}

pub fn check_game_safety(exe_name: &str) -> Option<GameSafetyWarning> {
    let lower = exe_name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "cs2.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::Restricted,
            title: "Not recommended — Counter-Strike 2",
            message: "Valve bans SOCD / Snap Tap on official servers (auto-kick) and FACEIT/ESL prohibit it.",
        }),
        "cod.exe" | "codhq.exe" | "iw8ship.exe" | "iw9ship.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::Restricted,
            title: "Not recommended — Call of Duty",
            message: "Ricochet anti-cheat actively targets external software input hooks and SendInput automation.",
        }),
        "escapefromtarkov.exe" | "escapefromtarkovbe.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::Restricted,
            title: "Not recommended — Escape from Tarkov",
            message: "BattlEye heavily penalizes third-party software input-injection utilities.",
        }),
        "valorant-win64-shipping.exe" | "valorant.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::Caution,
            title: "Caution — VALORANT (Vanguard)",
            message: "Hardware SOCD is allowed in ranked/VCT, but Vanguard scrutinizes third-party software SendInput hooks.",
        }),
        "fortniteclient-win64-shipping.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::Caution,
            title: "Caution — Fortnite",
            message: "No casual blanket ban, but Epic competitive and tournament rules prohibit input automation.",
        }),
        "streetfighter6.exe" | "2xko.exe" => Some(GameSafetyWarning {
            level: SafetyLevel::NeutralRequired,
            title: "Use Neutral mode — Tournament rule",
            message: "Fighting game tournament rules generally ban Last-Win (Opposite) and require Neutral SOCD cleaning.",
        }),
        "rainbowsix.exe" | "rustclient.exe" | "r5apex.exe" | "r5apex_dx12.exe" | "huntgame.exe" => {
            Some(GameSafetyWarning {
                level: SafetyLevel::Caution,
                title: "Anti-cheat notice",
                message: "No explicit SOCD ban in standard matchmaking, though kernel anti-cheats may scrutinize software hooks.",
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_restricted_games_case_insensitively() {
        let cs = check_game_safety("CS2.EXE").expect("cs2 warning");
        assert_eq!(cs.level, SafetyLevel::Restricted);

        let cod = check_game_safety("cod.exe").expect("cod warning");
        assert_eq!(cod.level, SafetyLevel::Restricted);

        let eft = check_game_safety("EscapeFromTarkov.exe").expect("eft warning");
        assert_eq!(eft.level, SafetyLevel::Restricted);
    }

    #[test]
    fn detects_caution_and_neutral_games() {
        let val = check_game_safety("VALORANT-Win64-Shipping.exe").expect("val warning");
        assert_eq!(val.level, SafetyLevel::Caution);

        let sf6 = check_game_safety("StreetFighter6.exe").expect("sf6 warning");
        assert_eq!(sf6.level, SafetyLevel::NeutralRequired);

        assert!(check_game_safety("notepad.exe").is_none());
    }
}
