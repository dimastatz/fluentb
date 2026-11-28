//! User settings: hotkeys, transcription, and rewrite style.
//!
//! [`parse`] turns TOML text into a [`Config`] without any I/O; [`load`] is the only
//! function that touches the file system. Both always return a usable `Config`:
//! anything invalid falls back to its default and produces a [`ConfigWarning`].

mod edit;
mod load;
mod parse;
mod values;
mod warning;

pub use edit::set_string;
pub use load::{default_path, load, path_for, DEFAULT_FILE};
pub use parse::parse;
pub use values::{
    Choice, CliModel, CliTool, DictationMode, Language, ModelSize, RewriteEngine, RewriteModel,
    Style, WhisperModel,
};
pub use warning::ConfigWarning;

use crate::accelerator::{Accelerator, Key, Modifier};
use crate::facade::{Hotkey, HotkeyBinding};
use crate::platform::Os;
use std::path::PathBuf;

/// Every user-configurable setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub hotkeys: Hotkeys,
    pub dictation: Dictation,
    pub rewrite: Rewrite,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkeys {
    pub dictate: Accelerator,
    pub rewrite: Accelerator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictation {
    pub model: Choice<WhisperModel>,
    pub language: Language,
    pub mode: DictationMode,
    /// Play a short sound when recording starts and stops.
    pub sounds: bool,
    /// Recording stops on its own after this many seconds.
    pub max_recording_seconds: u32,
}

impl Dictation {
    pub const DEFAULT_MAX_RECORDING_SECONDS: u32 = 120;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewrite {
    pub style: Style,
    /// A local model, or an installed CLI such as Claude Code (opt-in; sends text to
    /// its provider).
    pub model: Choice<RewriteEngine>,
    /// Keep the model in memory instead of unloading it when idle.
    pub keep_loaded: bool,
    /// Minutes without a rewrite before the model is unloaded to free memory.
    pub unload_after_minutes: u32,
    /// Longer selections are refused rather than rewritten.
    pub max_characters: usize,
    /// Where the `claude` executable is, if fluentb can't find it by itself.
    pub claude_path: Option<PathBuf>,
    /// Where the `codex` executable is, if fluentb can't find it by itself.
    pub codex_path: Option<PathBuf>,
    /// A rewrite through a CLI is stopped after this many seconds.
    pub cli_timeout_seconds: u32,
}

impl Rewrite {
    pub const DEFAULT_UNLOAD_AFTER_MINUTES: u32 = 1;
    pub const DEFAULT_MAX_CHARACTERS: usize = 4_000;
    pub const DEFAULT_CLI_TIMEOUT_SECONDS: u32 = 30;

    /// The configured path of `tool`'s executable, if any.
    #[must_use]
    pub fn cli_path(&self, tool: CliTool) -> Option<&PathBuf> {
        match tool {
            CliTool::Claude => self.claude_path.as_ref(),
            CliTool::Codex => self.codex_path.as_ref(),
        }
    }
}

impl Config {
    /// The settings used when the config file is missing or a value is invalid.
    #[must_use]
    pub fn defaults(os: Os) -> Self {
        Self {
            hotkeys: Hotkeys::defaults(os),
            dictation: Dictation {
                model: Choice::Auto,
                language: Language::Auto,
                mode: DictationMode::Toggle,
                sounds: true,
                max_recording_seconds: Dictation::DEFAULT_MAX_RECORDING_SECONDS,
            },
            rewrite: Rewrite {
                style: Style::Neutral,
                model: Choice::Auto,
                keep_loaded: false,
                unload_after_minutes: Rewrite::DEFAULT_UNLOAD_AFTER_MINUTES,
                max_characters: Rewrite::DEFAULT_MAX_CHARACTERS,
                claude_path: None,
                codex_path: None,
                cli_timeout_seconds: Rewrite::DEFAULT_CLI_TIMEOUT_SECONDS,
            },
        }
    }

    /// The hotkeys to register with the platform.
    #[must_use]
    pub fn bindings(&self) -> Vec<HotkeyBinding> {
        vec![
            HotkeyBinding {
                hotkey: Hotkey::Dictate,
                accelerator: self.hotkeys.dictate.clone(),
            },
            HotkeyBinding {
                hotkey: Hotkey::Rewrite,
                accelerator: self.hotkeys.rewrite.clone(),
            },
        ]
    }
}

impl Hotkeys {
    /// `Cmd+Shift+D` and `Cmd+Shift+R`, where Cmd is Ctrl outside macOS.
    #[must_use]
    pub fn defaults(os: Os) -> Self {
        let primary = match os {
            Os::MacOs => Modifier::Meta,
            Os::Windows | Os::Linux => Modifier::Ctrl,
        };
        let with = |key| Accelerator::new([primary, Modifier::Shift], Key::Char(key));
        Self {
            dictate: with('D'),
            rewrite: with('R'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accelerator;

    #[test]
    fn default_hotkeys_match_the_documented_strings() {
        [Os::MacOs, Os::Windows, Os::Linux]
            .into_iter()
            .for_each(|os| {
                let hotkeys = Hotkeys::defaults(os);
                assert_eq!(accelerator::parse("Cmd+Shift+D", os), Ok(hotkeys.dictate));
                assert_eq!(accelerator::parse("Cmd+Shift+R", os), Ok(hotkeys.rewrite));
            });
    }

    #[test]
    fn finds_each_tools_configured_path() {
        let rewrite = Rewrite {
            claude_path: Some("/a/claude".into()),
            ..Config::defaults(Os::MacOs).rewrite
        };

        assert_eq!(
            rewrite.cli_path(CliTool::Claude),
            Some(&PathBuf::from("/a/claude"))
        );
        assert_eq!(rewrite.cli_path(CliTool::Codex), None);
    }

    #[test]
    fn bindings_cover_both_hotkeys() {
        let config = Config::defaults(Os::MacOs);

        assert_eq!(
            config.bindings(),
            [
                HotkeyBinding {
                    hotkey: Hotkey::Dictate,
                    accelerator: config.hotkeys.dictate.clone(),
                },
                HotkeyBinding {
                    hotkey: Hotkey::Rewrite,
                    accelerator: config.hotkeys.rewrite.clone(),
                },
            ]
        );
    }
}
