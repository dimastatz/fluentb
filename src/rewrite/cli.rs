//! Rewriting through an installed AI coding CLI, Claude Code or Codex (spec M11).
//!
//! Unlike the local models, these send the selected text to Anthropic or OpenAI with
//! the user's own account, so they are opt-in only and need the user's consent once
//! per tool. Everything here is pure: finding the executable among candidate paths,
//! the command line, the prompt, the child's environment, and turning a failure into
//! a message. Starting and stopping the process is left to each platform adapter.
//!
//! The user's text only ever goes to the child's stdin: never into its arguments,
//! which other processes can read, and never into a message or log line.

use super::prompt::{examples, instructions};
use crate::config::{CliModel, CliTool, Style};
use crate::facade::ModelStatus;
use crate::platform::Os;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The product name, as its maker writes it.
#[must_use]
pub const fn product(tool: CliTool) -> &'static str {
    match tool {
        CliTool::Claude => "Claude Code",
        CliTool::Codex => "Codex",
    }
}

/// The company the text is sent to.
#[must_use]
pub const fn provider(tool: CliTool) -> &'static str {
    match tool {
        CliTool::Claude => "Anthropic",
        CliTool::Codex => "OpenAI",
    }
}

/// The short name used in messages, e.g. "Claude didn't answer in time".
#[must_use]
pub const fn short_name(tool: CliTool) -> &'static str {
    match tool {
        CliTool::Claude => "Claude",
        CliTool::Codex => "Codex",
    }
}

/// How a CLI model is named in the menu, e.g. "Claude Sonnet" or "Codex, default model".
#[must_use]
pub fn display_name(model: &CliModel) -> String {
    let name = short_name(model.tool);
    match model.model.as_deref() {
        None => format!("{name}, default model"),
        Some(alias) if model.tool.aliases().contains(&alias) => {
            format!("{name} {}", capitalized(alias))
        }
        Some(id) => format!("{name} {id}"),
    }
}

/// The models the menu offers for `tool`: each alias, then the CLI's default.
#[must_use]
pub fn presets(tool: CliTool) -> Vec<CliModel> {
    tool.aliases()
        .iter()
        .map(|alias| Some((*alias).to_owned()))
        .chain([None])
        .map(|model| CliModel { tool, model })
        .collect()
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

// Finding the executable

/// The file names `tool`'s executable may have on `os`.
#[must_use]
pub fn executable_names(tool: CliTool, os: Os) -> Vec<String> {
    let name = tool.id();
    match os {
        Os::MacOs | Os::Linux => vec![name.to_owned()],
        Os::Windows => vec![format!("{name}.exe"), format!("{name}.cmd")],
    }
}

/// Splits a `PATH`-style variable on `os`'s separator, skipping empty entries.
#[must_use]
pub fn split_path(value: &str, os: Os) -> Vec<PathBuf> {
    let separator = match os {
        Os::MacOs | Os::Linux => ':',
        Os::Windows => ';',
    };
    value
        .split(separator)
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Folders the CLIs' installers commonly use. A menu-bar app doesn't get the shell's
/// `PATH`, so these are searched as well.
#[must_use]
pub fn well_known_dirs(os: Os, home: Option<&Path>) -> Vec<PathBuf> {
    let in_home: &[&str] = match os {
        Os::MacOs | Os::Linux => &[
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
        ],
        Os::Windows => &["AppData/Roaming/npm", ".local/bin"],
    };
    let system: &[&str] = match os {
        Os::MacOs => &["/opt/homebrew/bin", "/usr/local/bin"],
        Os::Linux => &["/usr/local/bin", "/usr/bin"],
        Os::Windows => &[],
    };
    home.into_iter()
        .flat_map(|home| in_home.iter().map(move |dir| home.join(dir)))
        .chain(system.iter().map(PathBuf::from))
        .collect()
}

/// Where to look for `tool`, in order: the path from the config, each folder on
/// `path_var`, then the well-known install folders. No duplicates.
#[must_use]
pub fn candidates(
    tool: CliTool,
    os: Os,
    configured: Option<&Path>,
    path_var: Option<&str>,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let names = executable_names(tool, os);
    let dirs = path_var
        .map(|value| split_path(value, os))
        .unwrap_or_default()
        .into_iter()
        .chain(well_known_dirs(os, home));
    configured
        .map(Path::to_path_buf)
        .into_iter()
        .chain(dirs.flat_map(|dir| names.iter().map(move |name| dir.join(name))))
        .fold(Vec::new(), |found, path| {
            if found.contains(&path) {
                found
            } else {
                [found, vec![path]].concat()
            }
        })
}

/// The first candidate that is an executable file.
#[must_use]
pub fn find(candidates: &[PathBuf], is_executable: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    candidates.iter().find(|path| is_executable(path)).cloned()
}

// Running a rewrite

/// What to send a CLI: a system prompt passed as an argument (rules and examples, no
/// user text), and the input written to its stdin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliPrompt {
    pub system: String,
    pub stdin: String,
}

/// The prompt asking `tool` to rewrite `text` in `style`, with the same rules and
/// worked examples as the local models.
#[must_use]
pub fn prompt(tool: CliTool, text: &str, style: Style) -> CliPrompt {
    let rules = format!(
        "{}\n- The text to rewrite is between <text> and </text>.\n\nExamples:\n\n{}",
        instructions(style),
        examples(style)
            .into_iter()
            .map(|(input, output)| format!("<text>\n{input}\n</text>\n{output}"))
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    let wrapped = format!("<text>\n{text}\n</text>");
    match tool {
        CliTool::Claude => CliPrompt {
            system: rules,
            stdin: wrapped,
        },
        // `codex exec` has no system prompt option, so the rules lead the input.
        CliTool::Codex => CliPrompt {
            system: String::new(),
            stdin: format!("{rules}\n\nRewrite this text:\n\n{wrapped}"),
        },
    }
}

/// The arguments after the executable. Every tool is switched off, so the model can
/// only answer with text. `answer_file` is where Codex writes its final answer.
#[must_use]
pub fn args(model: &CliModel, system: &str, answer_file: &Path) -> Vec<OsString> {
    let model_flag = match model.tool {
        CliTool::Claude => "--model",
        CliTool::Codex => "-m",
    };
    let chosen: Vec<OsString> = model
        .model
        .iter()
        .flat_map(|model| [model_flag.into(), model.into()])
        .collect();
    match model.tool {
        CliTool::Claude => [
            "-p",
            "--output-format",
            "text",
            // No tools, no MCP servers, no saved session, and none of the user's
            // settings or hooks.
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--setting-sources",
            "",
            "--system-prompt",
            system,
        ]
        .into_iter()
        .map(OsString::from)
        .chain(chosen)
        .collect(),
        CliTool::Codex => [
            "exec",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--color",
            "never",
            "--output-last-message",
        ]
        .into_iter()
        .map(OsString::from)
        .chain([answer_file.as_os_str().to_owned()])
        .chain(chosen)
        // Read the prompt from stdin.
        .chain(["-".into()])
        .collect(),
    }
}

/// The model's answer: Codex's answer file when it wrote one, otherwise stdout.
#[must_use]
pub fn answer(tool: CliTool, stdout: &str, answer_file: Option<String>) -> String {
    match (tool, answer_file) {
        (CliTool::Codex, Some(answer)) if !answer.trim().is_empty() => answer,
        _ => stdout.to_owned(),
    }
}

/// The environment variables the child gets: only what it needs to run and log in,
/// never the rest of fluentb's environment. `PATH` starts with `extra_path` (the
/// executable's folder, so an npm-installed CLI finds `node`) and the well-known
/// install folders.
#[must_use]
pub fn child_env(
    vars: impl IntoIterator<Item = (String, String)>,
    tool: CliTool,
    extra_path: &[PathBuf],
    os: Os,
) -> Vec<(String, String)> {
    const KEEP: [&str; 23] = [
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "ALL_PROXY",
        "NODE_EXTRA_CA_CERTS",
        "SSL_CERT_FILE",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "PATHEXT",
        "COMSPEC",
        "XDG_CONFIG_HOME",
    ];
    const PREFIXES: [&str; 4] = ["ANTHROPIC_", "CLAUDE_", "OPENAI_", "CODEX_"];
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let path = extra_path
        .iter()
        .cloned()
        .chain(
            vars.iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("PATH"))
                .flat_map(|(_, value)| split_path(value, os)),
        )
        .chain(well_known_dirs(os, None))
        .fold(Vec::new(), |dirs: Vec<PathBuf>, dir| {
            if dirs.contains(&dir) {
                dirs
            } else {
                [dirs, vec![dir]].concat()
            }
        });
    let separator = match os {
        Os::MacOs | Os::Linux => ":",
        Os::Windows => ";",
    };
    let kept = vars.into_iter().filter(|(name, _)| {
        let upper = name.to_ascii_uppercase();
        KEEP.contains(&upper.as_str()) || PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
    });
    let quiet: &[(&str, &str)] = match tool {
        // No auto-updates, telemetry or other traffic besides the rewrite itself.
        CliTool::Claude => &[
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ("DISABLE_AUTOUPDATER", "1"),
        ],
        CliTool::Codex => &[],
    };
    kept.chain([(
        "PATH".to_owned(),
        path.iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(separator),
    )])
    .chain([("NO_COLOR".to_owned(), "1".to_owned())])
    .chain(
        quiet
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
    .collect()
}

// Failures

/// Why a CLI rewrite failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The executable is gone.
    NotInstalled,
    NotLoggedIn,
    /// The CLI doesn't know the model, or the account can't use it.
    UnknownModel,
    UsageLimit,
    Offline,
    TimedOut,
    Other,
}

/// Works out why a CLI exited with an error from what it printed (stdout and stderr
/// together). Used only to choose a message: the output itself is never shown or
/// logged, since it may quote the user's text.
#[must_use]
pub fn classify(output: &str) -> Failure {
    let output = output.to_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|needle| output.contains(needle));
    if any(&[
        "not logged in",
        "/login",
        "please log in",
        "codex login",
        "invalid api key",
        "authentication",
        "unauthorized",
    ]) {
        Failure::NotLoggedIn
    } else if any(&[
        "selected model",
        "model not found",
        "unknown model",
        "model_not_found",
        "does not exist",
        "not supported model",
    ]) {
        Failure::UnknownModel
    } else if any(&[
        "usage limit",
        "rate limit",
        "limit reached",
        "quota",
        "credit balance",
    ]) {
        Failure::UsageLimit
    } else if any(&[
        "enotfound",
        "econnrefused",
        "econnreset",
        "etimedout",
        "getaddrinfo",
        "network",
        "unable to connect",
        "connection error",
        "fetch failed",
        "offline",
    ]) {
        Failure::Offline
    } else {
        Failure::Other
    }
}

/// What to tell the user about `failure`. Never includes the CLI's output.
#[must_use]
pub fn message(model: &CliModel, failure: Failure) -> String {
    let tool = model.tool;
    let name = short_name(tool);
    match failure {
        Failure::NotInstalled => format!(
            "{} wasn't found. Install it, or choose a local model from the Rewrite model menu.",
            product(tool)
        ),
        Failure::NotLoggedIn => format!(
            "log in to {} first: run `{}` in Terminal",
            product(tool),
            tool.id()
        ),
        Failure::UnknownModel => format!(
            "{name} doesn't offer the model \"{}\". Choose another one from the Rewrite model menu",
            model.model.as_deref().unwrap_or("default")
        ),
        Failure::UsageLimit => {
            format!("{name} usage limit reached. Try again later, or switch to a local model")
        }
        Failure::Offline => {
            format!("couldn't reach {name}. Check your connection, or switch to a local model")
        }
        Failure::TimedOut => {
            format!("{name} didn't answer in time. Try again, or raise rewrite.cli_timeout_seconds")
        }
        Failure::Other => format!("rewrite with {name} failed"),
    }
}

// Consent

/// The file whose presence means the user agreed to send text to `tool`'s provider;
/// kept next to the config.
#[must_use]
pub fn consent_marker(config_path: &Path, tool: CliTool) -> PathBuf {
    config_path.with_file_name(format!("cloud_rewrite_consent_{}", tool.id()))
}

/// The question asked before a CLI is used for the first time.
#[must_use]
pub fn consent_question(tool: CliTool) -> String {
    format!(
        "Rewrite will send the text you select to {} using your {} account, instead of \
         rewriting it on this computer.\n\nDictation always stays on this computer.",
        provider(tool),
        product(tool)
    )
}

/// The button that gives consent.
#[must_use]
pub fn consent_button(tool: CliTool) -> String {
    format!("Use {}", short_name(tool))
}

/// Whether a CLI engine can rewrite: it must be installed, and the user must have
/// agreed to send text to its provider.
#[must_use]
pub fn status(model: &CliModel, installed: bool, consented: bool) -> ModelStatus {
    let tool = model.tool;
    if !installed {
        ModelStatus::Unavailable(message(model, Failure::NotInstalled))
    } else if consented {
        ModelStatus::Ready
    } else {
        ModelStatus::Unavailable(format!(
            "Rewrite with {} sends your text to {}, so it needs your OK first: choose {} again \
             from the Rewrite model menu.",
            short_name(tool),
            provider(tool),
            display_name(model)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(tool: CliTool, model: Option<&str>) -> CliModel {
        CliModel {
            tool,
            model: model.map(str::to_owned),
        }
    }

    fn strings(args: &[OsString]) -> Vec<&str> {
        args.iter().map(|arg| arg.to_str().unwrap()).collect()
    }

    #[test]
    fn names_models_for_the_menu() {
        assert_eq!(
            display_name(&model(CliTool::Claude, Some("sonnet"))),
            "Claude Sonnet"
        );
        assert_eq!(
            display_name(&model(CliTool::Claude, None)),
            "Claude, default model"
        );
        assert_eq!(
            display_name(&model(CliTool::Claude, Some("claude-opus-5-5"))),
            "Claude claude-opus-5-5"
        );
        assert_eq!(
            display_name(&model(CliTool::Codex, Some("gpt-5"))),
            "Codex gpt-5"
        );
        assert_eq!(capitalized(""), "");
        assert_eq!(
            [product(CliTool::Codex), provider(CliTool::Codex)],
            ["Codex", "OpenAI"]
        );
    }

    #[test]
    fn offers_each_alias_then_the_default() {
        assert_eq!(
            presets(CliTool::Claude),
            [
                model(CliTool::Claude, Some("opus")),
                model(CliTool::Claude, Some("sonnet")),
                model(CliTool::Claude, Some("haiku")),
                model(CliTool::Claude, Some("fable")),
                model(CliTool::Claude, None),
            ]
        );
        assert_eq!(presets(CliTool::Codex), [model(CliTool::Codex, None)]);
    }

    #[test]
    fn looks_in_the_config_then_path_then_install_folders() {
        let home = Path::new("/Users/me");

        let found = candidates(
            CliTool::Claude,
            Os::MacOs,
            Some(Path::new("/custom/claude")),
            Some("/usr/bin::/opt/homebrew/bin"),
            Some(home),
        );

        assert_eq!(
            found,
            [
                "/custom/claude",
                "/usr/bin/claude",
                "/opt/homebrew/bin/claude",
                "/Users/me/.local/bin/claude",
                "/Users/me/.claude/local/claude",
                "/Users/me/.npm-global/bin/claude",
                "/Users/me/.bun/bin/claude",
                "/Users/me/.volta/bin/claude",
                "/usr/local/bin/claude",
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn candidates_differ_by_os() {
        let windows = candidates(
            CliTool::Codex,
            Os::Windows,
            None,
            Some(r"C:\bin;"),
            Some(Path::new(r"C:\Users\me")),
        );
        assert_eq!(windows.len(), 6);
        assert!(windows[0].ends_with("codex.exe"), "{windows:?}");
        assert!(windows[1].ends_with("codex.cmd"), "{windows:?}");

        let linux = candidates(CliTool::Codex, Os::Linux, None, None, None);
        assert_eq!(
            linux,
            [
                PathBuf::from("/usr/local/bin/codex"),
                PathBuf::from("/usr/bin/codex")
            ]
        );
    }

    #[test]
    fn finds_the_first_executable_candidate() {
        let paths = [PathBuf::from("/a/claude"), PathBuf::from("/b/claude")];

        assert_eq!(
            find(&paths, |path| path.starts_with("/b")),
            Some(PathBuf::from("/b/claude"))
        );
        assert_eq!(find(&paths, |_| false), None);
    }

    #[test]
    fn claude_gets_rules_as_the_system_prompt_and_text_on_stdin() {
        let prompt = prompt(CliTool::Claude, "i has a idea", Style::Casual);

        assert_eq!(prompt.stdin, "<text>\ni has a idea\n</text>");
        assert!(prompt.system.starts_with(&instructions(Style::Casual)));
        assert!(prompt.system.contains(
            "<text>\nsry cant join today, kid is sick. the notes i send you tomorow ok?\n</text>\n\
             Sorry, I can't join today because my kid is sick."
        ));
        assert!(!prompt.system.contains("i has a idea"));
        assert!(!prompt.system.contains("PostgreSQL"), "technical only");
        assert!(super::prompt(CliTool::Claude, "x", Style::Technical)
            .system
            .contains("PostgreSQL"));
    }

    #[test]
    fn codex_gets_everything_on_stdin() {
        let prompt = prompt(CliTool::Codex, "i has a idea", Style::Neutral);

        assert_eq!(prompt.system, "");
        assert!(prompt.stdin.starts_with(&instructions(Style::Neutral)));
        assert!(prompt
            .stdin
            .ends_with("Rewrite this text:\n\n<text>\ni has a idea\n</text>"));
    }

    #[test]
    fn claude_runs_without_tools_settings_or_saved_sessions() {
        let answer = Path::new("/tmp/x/answer.txt");

        assert_eq!(
            strings(&args(
                &model(CliTool::Claude, Some("sonnet")),
                "RULES",
                answer
            )),
            [
                "-p",
                "--output-format",
                "text",
                "--tools",
                "",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--setting-sources",
                "",
                "--system-prompt",
                "RULES",
                "--model",
                "sonnet",
            ]
        );
        let default = args(&model(CliTool::Claude, None), "RULES", answer);
        assert!(!strings(&default).contains(&"--model"));
    }

    #[test]
    fn codex_runs_read_only_and_reads_the_prompt_from_stdin() {
        let answer = Path::new("/tmp/x/answer.txt");

        assert_eq!(
            strings(&args(&model(CliTool::Codex, Some("gpt-5")), "", answer)),
            [
                "exec",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--color",
                "never",
                "--output-last-message",
                "/tmp/x/answer.txt",
                "-m",
                "gpt-5",
                "-",
            ]
        );
        assert_eq!(
            strings(&args(&model(CliTool::Codex, None), "", answer)).last(),
            Some(&"-")
        );
    }

    #[test]
    fn the_text_is_never_an_argument() {
        let text = "secret draft";
        CliTool::ALL.into_iter().for_each(|tool| {
            let prompt = prompt(tool, text, Style::Neutral);
            let args = args(&model(tool, None), &prompt.system, Path::new("/a"));

            assert!(prompt.stdin.contains(text));
            assert!(
                args.iter().all(|arg| !arg.to_string_lossy().contains(text)),
                "{tool:?}"
            );
        });
    }

    #[test]
    fn prefers_codexs_answer_file() {
        assert_eq!(
            answer(CliTool::Codex, "log", Some("Fixed.".into())),
            "Fixed."
        );
        assert_eq!(
            answer(CliTool::Codex, "Fixed.", Some(" \n".into())),
            "Fixed."
        );
        assert_eq!(answer(CliTool::Codex, "Fixed.", None), "Fixed.");
        assert_eq!(
            answer(CliTool::Claude, "Fixed.", Some("other".into())),
            "Fixed."
        );
    }

    #[test]
    fn the_child_gets_only_what_it_needs() {
        let vars = [
            ("HOME", "/Users/me"),
            ("USER", "me"),
            ("PATH", "/usr/bin:/bin"),
            ("ANTHROPIC_API_KEY", "k"),
            ("https_proxy", "http://proxy"),
            ("AWS_SECRET_ACCESS_KEY", "s"),
            ("DYLD_INSERT_LIBRARIES", "/evil.dylib"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()));

        let env = child_env(
            vars,
            CliTool::Claude,
            &[
                PathBuf::from("/Users/me/.nvm/bin"),
                PathBuf::from("/usr/bin"),
            ],
            Os::MacOs,
        );

        let get = |name: &str| {
            env.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("HOME"), Some("/Users/me"));
        assert_eq!(get("ANTHROPIC_API_KEY"), Some("k"));
        assert_eq!(get("https_proxy"), Some("http://proxy"));
        assert_eq!(get("AWS_SECRET_ACCESS_KEY"), None);
        assert_eq!(get("DYLD_INSERT_LIBRARIES"), None);
        assert_eq!(
            get("PATH"),
            Some("/Users/me/.nvm/bin:/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        );
        assert_eq!(get("NO_COLOR"), Some("1"));
        assert_eq!(get("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"), Some("1"));
        assert_eq!(get("DISABLE_AUTOUPDATER"), Some("1"));
    }

    #[test]
    fn child_path_uses_the_oss_separator() {
        let env = child_env(
            [("Path".to_owned(), r"C:\Windows".to_owned())],
            CliTool::Codex,
            &[PathBuf::from(r"C:\npm")],
            Os::Windows,
        );

        assert_eq!(
            env,
            [
                ("PATH".to_owned(), r"C:\npm;C:\Windows".to_owned()),
                ("NO_COLOR".to_owned(), "1".to_owned()),
            ]
        );
    }

    #[test]
    fn classifies_what_the_cli_printed() {
        let cases = [
            ("Not logged in · Please run /login", Failure::NotLoggedIn),
            ("Error: Invalid API key", Failure::NotLoggedIn),
            (
                "There's an issue with the selected model (x). It may not exist or you may \
                 not have access to it.",
                Failure::UnknownModel,
            ),
            ("Claude usage limit reached", Failure::UsageLimit),
            ("429 rate limit", Failure::UsageLimit),
            ("getaddrinfo ENOTFOUND api.anthropic.com", Failure::Offline),
            ("stream error: network unreachable", Failure::Offline),
            ("something odd", Failure::Other),
        ];

        cases.into_iter().for_each(|(output, failure)| {
            assert_eq!(classify(output), failure, "{output}");
        });
    }

    #[test]
    fn messages_never_include_the_output_and_say_what_to_do() {
        let sonnet = model(CliTool::Claude, Some("sonnet"));
        let cases = [
            (
                Failure::NotInstalled,
                "Claude Code wasn't found. Install it, or choose a local model from the Rewrite model menu.",
            ),
            (
                Failure::NotLoggedIn,
                "log in to Claude Code first: run `claude` in Terminal",
            ),
            (
                Failure::UnknownModel,
                "Claude doesn't offer the model \"sonnet\". Choose another one from the Rewrite model menu",
            ),
            (
                Failure::UsageLimit,
                "Claude usage limit reached. Try again later, or switch to a local model",
            ),
            (
                Failure::Offline,
                "couldn't reach Claude. Check your connection, or switch to a local model",
            ),
            (
                Failure::TimedOut,
                "Claude didn't answer in time. Try again, or raise rewrite.cli_timeout_seconds",
            ),
            (Failure::Other, "rewrite with Claude failed"),
        ];

        cases.into_iter().for_each(|(failure, expected)| {
            assert_eq!(message(&sonnet, failure), expected);
        });
        assert!(
            message(&model(CliTool::Codex, None), Failure::UnknownModel).contains("\"default\"")
        );
    }

    #[test]
    fn consent_is_kept_per_tool_next_to_the_config() {
        let config = Path::new("/c/fluentb/config.toml");

        assert_eq!(
            consent_marker(config, CliTool::Claude),
            Path::new("/c/fluentb/cloud_rewrite_consent_claude")
        );
        assert_eq!(
            consent_marker(config, CliTool::Codex),
            Path::new("/c/fluentb/cloud_rewrite_consent_codex")
        );
        assert_eq!(
            consent_question(CliTool::Codex),
            "Rewrite will send the text you select to OpenAI using your Codex account, instead \
             of rewriting it on this computer.\n\nDictation always stays on this computer."
        );
        assert_eq!(consent_button(CliTool::Claude), "Use Claude");
    }

    #[test]
    fn a_cli_engine_needs_the_executable_and_consent() {
        let sonnet = model(CliTool::Claude, Some("sonnet"));

        assert_eq!(status(&sonnet, true, true), ModelStatus::Ready);
        assert_eq!(
            status(&sonnet, false, true),
            ModelStatus::Unavailable(message(&sonnet, Failure::NotInstalled))
        );
        assert_eq!(
            status(&sonnet, true, false),
            ModelStatus::Unavailable(
                "Rewrite with Claude sends your text to Anthropic, so it needs your OK first: \
                 choose Claude Sonnet again from the Rewrite model menu."
                    .into()
            )
        );
    }
}
