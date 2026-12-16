//! Temporary-file patterns, grouped by remote OS. Add new patterns here only.

use super::models::OsKind;

#[derive(Debug, Clone)]
pub struct TempRule {
    pub relative: String,
}

pub fn rules_for(os: OsKind) -> Vec<TempRule> {
    match os {
        OsKind::Linux => vec![
            TempRule {
                relative: ".cache".into(),
            },
            TempRule {
                relative: ".local/share/Trash".into(),
            },
            TempRule {
                relative: ".tmp".into(),
            },
        ],
        OsKind::Macos => vec![
            TempRule {
                relative: "Library/Caches".into(),
            },
            TempRule {
                relative: ".Trash".into(),
            },
            TempRule {
                relative: "Library/Logs".into(),
            },
        ],
        OsKind::Windows => vec![
            TempRule {
                relative: "AppData/Local/Temp".into(),
            },
            TempRule {
                relative: "AppData/Local/Microsoft/Windows/INetCache".into(),
            },
        ],
    }
}
