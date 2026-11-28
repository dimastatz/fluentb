//! The non-hotkey setting values and how they are written in the config file.

use std::fmt;
use std::str::FromStr;

/// A model setting: `auto` lets fluentb choose for this machine (see
/// `models::choose_whisper` and `models::choose_rewrite`), or the user fixes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice<T> {
    Auto,
    Fixed(T),
}

impl<T: fmt::Display> fmt::Display for Choice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::Fixed(value) => value.fmt(f),
        }
    }
}

impl<T: FromStr<Err = String>> FromStr for Choice<T> {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text {
            "auto" => Ok(Self::Auto),
            other => other
                .parse()
                .map(Self::Fixed)
                .map_err(|reason| reason.replacen("(expected ", "(expected auto, ", 1)),
        }
    }
}

/// A Whisper model size, as published by whisper.cpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSize {
    Tiny,
    Base,
    Small,
    Medium,
    LargeV3,
}

/// Which Whisper model transcribes speech, e.g. `base.en`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhisperModel {
    pub size: ModelSize,
    /// The `.en` variant: English only, faster and more accurate for English.
    pub english_only: bool,
}

/// The spoken language Whisper should expect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Language {
    /// Let Whisper detect the language.
    Auto,
    /// A two-letter ISO 639-1 code such as `en` or `he`.
    Code(String),
}

/// How the Dictate hotkey controls recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationMode {
    /// Press once to start, again to stop.
    Toggle,
    /// Hold to record, release to stop.
    PushToTalk,
}

/// The local language model that rewrites text. All run on-device with llama.cpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewriteModel {
    /// Qwen3 0.6B: the smallest, about 400 MB, but unreliable at fixing grammar. Apache 2.0.
    Qwen3_0_6B,
    /// Qwen3 4B: the most capable. Apache 2.0.
    Qwen3_4B,
    /// Gemma 3 4B: strong multilingual rewriting. Gemma Terms of Use.
    Gemma3_4B,
    /// Qwen3 1.7B: the default, about 1.1 GB. Apache 2.0.
    Qwen3_1_7B,
}

/// An AI coding CLI that can rewrite text with its provider's cloud models. Opt-in:
/// unlike the local models, it sends the selected text to that provider (spec M11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliTool {
    /// Anthropic's Claude Code (`claude`).
    Claude,
    /// OpenAI's Codex (`codex`).
    Codex,
}

/// A rewrite through an installed CLI: the tool, and the model to ask it for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CliModel {
    pub tool: CliTool,
    /// Passed to the CLI as is, e.g. `sonnet` or `claude-sonnet-5-5`; `None` uses the
    /// CLI's own default model. Always a valid [`CliModel::is_valid_model_id`].
    pub model: Option<String>,
}

/// Which engine rewrites text: a local model, or an installed CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RewriteEngine {
    Local(RewriteModel),
    Cli(CliModel),
}

/// The tone the rewrite engine aims for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Neutral,
    Casual,
    Formal,
    Concise,
    /// For engineers and architects: structured, precise, with technical terms.
    Technical,
}

impl ModelSize {
    pub const ALL: [Self; 5] = [
        Self::Tiny,
        Self::Base,
        Self::Small,
        Self::Medium,
        Self::LargeV3,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Base => "base",
            Self::Small => "small",
            Self::Medium => "medium",
            Self::LargeV3 => "large-v3",
        }
    }
}

impl RewriteModel {
    pub const ALL: [Self; 4] = [
        Self::Qwen3_0_6B,
        Self::Qwen3_1_7B,
        Self::Qwen3_4B,
        Self::Gemma3_4B,
    ];

    /// The name used in the config file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Qwen3_0_6B => "qwen3-0.6b",
            Self::Qwen3_4B => "qwen3-4b",
            Self::Gemma3_4B => "gemma3-4b",
            Self::Qwen3_1_7B => "qwen3-1.7b",
        }
    }
}

impl fmt::Display for RewriteModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for RewriteModel {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|model| model.id() == text)
            .ok_or_else(|| {
                format!(
                    "unknown rewrite model \"{text}\" \
                     (expected qwen3-0.6b, qwen3-1.7b, qwen3-4b, or gemma3-4b)"
                )
            })
    }
}

impl CliTool {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    /// The executable's name, which also starts its config values.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// Model aliases with a config value of their own, such as `claude-opus`. The CLI
    /// resolves each to the newest model of that family.
    #[must_use]
    pub const fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["opus", "sonnet", "haiku", "fable"],
            Self::Codex => &[],
        }
    }
}

impl CliModel {
    /// Whether `id` may be passed to a CLI as a model name: 1–64 letters, digits,
    /// `.`, `_` or `-`, starting with a letter or digit, so it can never be read as a
    /// command-line flag.
    #[must_use]
    pub fn is_valid_model_id(id: &str) -> bool {
        (1..=64).contains(&id.len())
            && id.starts_with(|c: char| c.is_ascii_alphanumeric())
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    }
}

impl fmt::Display for CliModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tool = self.tool.id();
        match self.model.as_deref() {
            None => f.write_str(tool),
            Some(alias) if self.tool.aliases().contains(&alias) => write!(f, "{tool}-{alias}"),
            Some(model) => write!(f, "{tool}:{model}"),
        }
    }
}

impl FromStr for CliModel {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        CliTool::ALL
            .into_iter()
            .find_map(|tool| {
                let id = tool.id();
                let model = |model: &str| {
                    Some(Ok(Self {
                        tool,
                        model: Some(model.to_owned()),
                    }))
                };
                if text == id {
                    return Some(Ok(Self { tool, model: None }));
                }
                if let Some(alias) = text
                    .strip_prefix(id)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .filter(|alias| tool.aliases().contains(alias))
                {
                    return model(alias);
                }
                let pinned = text.strip_prefix(id)?.strip_prefix(':')?;
                if Self::is_valid_model_id(pinned) {
                    model(pinned)
                } else {
                    Some(Err(format!(
                        "invalid model name \"{pinned}\" in \"{text}\" (use up to 64 letters, \
                         digits, '.', '_' and '-', starting with a letter or digit)"
                    )))
                }
            })
            .unwrap_or_else(|| Err(format!("unknown CLI model \"{text}\"")))
    }
}

impl RewriteEngine {
    /// The local model, if this engine is one.
    #[must_use]
    pub const fn local(&self) -> Option<RewriteModel> {
        match self {
            Self::Local(model) => Some(*model),
            Self::Cli(_) => None,
        }
    }
}

impl fmt::Display for RewriteEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(model) => model.fmt(f),
            Self::Cli(model) => model.fmt(f),
        }
    }
}

impl FromStr for RewriteEngine {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let pinned = CliTool::ALL
            .iter()
            .any(|tool| text.starts_with(&format!("{}:", tool.id())));
        text.parse()
            .map(Self::Local)
            .or_else(|_| text.parse().map(Self::Cli))
            .map_err(|reason: String| {
                if pinned {
                    reason
                } else {
                    format!(
                        "unknown rewrite model \"{text}\" (expected qwen3-0.6b, qwen3-1.7b, \
                         qwen3-4b, gemma3-4b, claude, claude-opus, claude-sonnet, claude-haiku, \
                         claude-fable, claude:<model>, codex, or codex:<model>)"
                    )
                }
            })
    }
}

impl fmt::Display for WhisperModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = if self.english_only { ".en" } else { "" };
        write!(f, "{}{suffix}", self.size.name())
    }
}

impl FromStr for WhisperModel {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (name, english_only) = text
            .strip_suffix(".en")
            .map_or((text, false), |name| (name, true));
        ModelSize::ALL
            .into_iter()
            .find(|size| size.name() == name)
            // whisper.cpp publishes no English-only large-v3.
            .filter(|size| !(english_only && *size == ModelSize::LargeV3))
            .map(|size| Self { size, english_only })
            .ok_or_else(|| {
                format!(
                    "unknown model \"{text}\" (expected tiny, base, small, or medium, \
                     optionally with .en, or large-v3)"
                )
            })
    }
}

impl FromStr for Language {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text {
            "auto" => Ok(Self::Auto),
            code if code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase()) => {
                Ok(Self::Code(code.into()))
            }
            _ => Err(format!(
                "unknown language \"{text}\" (expected \"auto\" or a two-letter code such as \"en\")"
            )),
        }
    }
}

impl FromStr for DictationMode {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text {
            "toggle" => Ok(Self::Toggle),
            "push-to-talk" => Ok(Self::PushToTalk),
            _ => Err(format!(
                "unknown mode \"{text}\" (expected toggle or push-to-talk)"
            )),
        }
    }
}

impl Style {
    /// Every style, in the order the menu lists them.
    pub const ALL: [Self; 5] = [
        Self::Neutral,
        Self::Casual,
        Self::Formal,
        Self::Concise,
        Self::Technical,
    ];

    /// The name used in the config file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Casual => "casual",
            Self::Formal => "formal",
            Self::Concise => "concise",
            Self::Technical => "technical",
        }
    }
}

impl fmt::Display for Style {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for Style {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|style| style.id() == text)
            .ok_or_else(|| {
                format!(
                    "unknown style \"{text}\" \
                     (expected neutral, casual, formal, concise, or technical)"
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_models_round_trip() {
        [
            "tiny",
            "tiny.en",
            "base",
            "base.en",
            "small",
            "small.en",
            "medium",
            "medium.en",
            "large-v3",
        ]
        .into_iter()
        .for_each(|name| {
            let model: WhisperModel = name.parse().unwrap();
            assert_eq!(model.to_string(), name);
        });
    }

    #[test]
    fn rejects_unknown_whisper_models() {
        ["huge", "large-v3.en", "base.EN", "", ".en"]
            .into_iter()
            .for_each(|name| {
                let error = name.parse::<WhisperModel>().unwrap_err();
                assert!(
                    error.starts_with(&format!("unknown model \"{name}\"")),
                    "{error}"
                );
            });
    }

    #[test]
    fn choices_are_auto_or_a_fixed_value() {
        assert_eq!("auto".parse(), Ok(Choice::<RewriteModel>::Auto));
        assert_eq!(
            "qwen3-1.7b".parse(),
            Ok(Choice::Fixed(RewriteModel::Qwen3_1_7B))
        );
        assert_eq!(Choice::<RewriteModel>::Auto.to_string(), "auto");
        assert_eq!(
            Choice::Fixed(RewriteModel::Gemma3_4B).to_string(),
            "gemma3-4b"
        );
        assert!("big"
            .parse::<Choice<RewriteModel>>()
            .unwrap_err()
            .ends_with("(expected auto, qwen3-0.6b, qwen3-1.7b, qwen3-4b, or gemma3-4b)"));
        assert!("big"
            .parse::<Choice<RewriteEngine>>()
            .unwrap_err()
            .starts_with("unknown rewrite model \"big\" (expected auto, qwen3-0.6b,"));
    }

    #[test]
    fn rewrite_models_round_trip() {
        RewriteModel::ALL.into_iter().for_each(|model| {
            assert_eq!(model.to_string().parse(), Ok(model));
        });
        assert!("qwen2.5-3b"
            .parse::<RewriteModel>()
            .unwrap_err()
            .starts_with("unknown rewrite model \"qwen2.5-3b\""));
    }

    fn cli(tool: CliTool, model: Option<&str>) -> CliModel {
        CliModel {
            tool,
            model: model.map(str::to_owned),
        }
    }

    #[test]
    fn parses_cli_models() {
        let cases = [
            ("claude", cli(CliTool::Claude, None)),
            ("claude-opus", cli(CliTool::Claude, Some("opus"))),
            ("claude-sonnet", cli(CliTool::Claude, Some("sonnet"))),
            ("claude-haiku", cli(CliTool::Claude, Some("haiku"))),
            ("claude-fable", cli(CliTool::Claude, Some("fable"))),
            (
                "claude:claude-sonnet-5-5",
                cli(CliTool::Claude, Some("claude-sonnet-5-5")),
            ),
            ("codex", cli(CliTool::Codex, None)),
            (
                "codex:gpt-5.1_mini",
                cli(CliTool::Codex, Some("gpt-5.1_mini")),
            ),
        ];

        cases.into_iter().for_each(|(text, model)| {
            assert_eq!(text.parse(), Ok(model.clone()), "{text}");
            assert_eq!(model.to_string(), text);
        });
        assert_eq!(
            "claude:opus".parse::<CliModel>().unwrap().to_string(),
            "claude-opus",
            "a pinned alias is the named model"
        );
    }

    #[test]
    fn rejects_cli_model_names_that_could_become_flags() {
        [
            "claude:--tools",
            "claude:",
            "codex:-m",
            "claude:a b",
            "codex:x;rm",
        ]
        .into_iter()
        .chain([format!("claude:{}", "a".repeat(65)).leak() as &str])
        .for_each(|text| {
            let error = text.parse::<CliModel>().unwrap_err();
            assert!(error.starts_with("invalid model name"), "{text}: {error}");
            let error = text.parse::<RewriteEngine>().unwrap_err();
            assert!(error.starts_with("invalid model name"), "{text}: {error}");
        });
        assert!(CliModel::is_valid_model_id(&"a".repeat(64)));
        ["claude-gpt", "codex-opus", "claudex", "gemini", ""]
            .into_iter()
            .for_each(|text| {
                assert_eq!(
                    text.parse::<CliModel>(),
                    Err(format!("unknown CLI model \"{text}\"")),
                    "{text}"
                );
            });
    }

    #[test]
    fn rewrite_engines_are_local_models_or_cli_models() {
        assert_eq!(
            "qwen3-4b".parse(),
            Ok(RewriteEngine::Local(RewriteModel::Qwen3_4B))
        );
        assert_eq!(
            "claude-haiku".parse(),
            Ok(RewriteEngine::Cli(cli(CliTool::Claude, Some("haiku"))))
        );
        assert_eq!(
            RewriteEngine::Local(RewriteModel::Gemma3_4B).local(),
            Some(RewriteModel::Gemma3_4B)
        );
        assert_eq!(RewriteEngine::Cli(cli(CliTool::Codex, None)).local(), None);
        assert_eq!(
            RewriteEngine::Cli(cli(CliTool::Codex, Some("o4"))).to_string(),
            "codex:o4"
        );
        assert_eq!(
            RewriteEngine::Local(RewriteModel::Qwen3_0_6B).to_string(),
            "qwen3-0.6b"
        );
        assert_eq!(
            "qwen2.5-3b".parse::<RewriteEngine>().unwrap_err(),
            "unknown rewrite model \"qwen2.5-3b\" (expected qwen3-0.6b, qwen3-1.7b, qwen3-4b, \
             gemma3-4b, claude, claude-opus, claude-sonnet, claude-haiku, claude-fable, \
             claude:<model>, codex, or codex:<model>)"
        );
    }

    #[test]
    fn parses_languages() {
        assert_eq!("auto".parse(), Ok(Language::Auto));
        assert_eq!("he".parse(), Ok(Language::Code("he".into())));
        ["EN", "eng", "e", "", "e1"].into_iter().for_each(|text| {
            assert!(text.parse::<Language>().is_err(), "{text:?}");
        });
    }

    #[test]
    fn parses_modes_and_styles() {
        assert_eq!("toggle".parse(), Ok(DictationMode::Toggle));
        assert_eq!("push-to-talk".parse(), Ok(DictationMode::PushToTalk));
        assert!("hold".parse::<DictationMode>().is_err());

        let styles = [
            ("neutral", Style::Neutral),
            ("casual", Style::Casual),
            ("formal", Style::Formal),
            ("concise", Style::Concise),
            ("technical", Style::Technical),
        ];
        styles
            .into_iter()
            .for_each(|(text, style)| assert_eq!(text.parse(), Ok(style)));
        assert_eq!(
            "pirate".parse::<Style>().unwrap_err(),
            "unknown style \"pirate\" (expected neutral, casual, formal, concise, or technical)"
        );
    }

    #[test]
    fn styles_round_trip() {
        Style::ALL.into_iter().for_each(|style| {
            assert_eq!(style.to_string().parse(), Ok(style));
        });
    }
}
