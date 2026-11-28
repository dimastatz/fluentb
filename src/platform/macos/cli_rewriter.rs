//! Rewriting through an installed Claude Code or Codex CLI (spec M11). Opt-in only:
//! the selected text goes to the CLI's provider with the user's account.
//!
//! Everything that can be pure (where to look, the command line, the prompt, the
//! environment, error messages) lives in `crate::rewrite::cli`; this module only
//! finds files, runs the process and stops it. The text is written to the child's
//! stdin; neither it nor anything the CLI prints is ever logged.

use super::notify;
use crate::config::{CliModel, CliTool, Rewrite, Style};
use crate::facade::{FacadeError, Result};
use crate::platform::{applescript, Os};
use crate::rewrite::cli::{self, Failure};
use crate::rewrite::{check_length, output::clean_output};
use std::fs::{self, DirBuilder};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often to check for Esc and the timeout while the CLI runs.
const POLL: Duration = Duration::from_millis(25);
/// More output than any rewrite needs; the rest is dropped.
const MAX_OUTPUT: u64 = 1 << 20;

pub struct CliRewriter {
    model: CliModel,
    configured: Option<PathBuf>,
    style: Style,
    max_characters: usize,
    timeout: Duration,
}

impl CliRewriter {
    pub fn new(model: CliModel, config: &Rewrite) -> Self {
        Self {
            configured: config.cli_path(model.tool).cloned(),
            model,
            style: config.style,
            max_characters: config.max_characters,
            timeout: Duration::from_secs(u64::from(config.cli_timeout_seconds)),
        }
    }

    pub fn set_style(&mut self, style: Style) {
        self.style = style;
    }

    /// Rewrites `text` with the CLI, stopping it with [`FacadeError::Cancelled`] once
    /// `cancel` is set.
    pub fn rewrite(&self, text: &str, cancel: &AtomicBool) -> Result<String> {
        check_length(text, self.max_characters).map_err(FacadeError::Rewrite)?;
        let tool = self.model.tool;
        let executable = locate(tool, self.configured.as_deref())
            .ok_or_else(|| self.failure(Failure::NotInstalled))?;
        let dir = TempDir::new()?;
        let answer_file = dir.path().join("answer.txt");
        let prompt = cli::prompt(tool, text, self.style);
        let extra_path: Vec<PathBuf> = executable
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .collect();
        let started = Instant::now();
        let mut child = Command::new(&executable)
            .args(cli::args(&self.model, &prompt.system, &answer_file))
            .current_dir(dir.path())
            .env_clear()
            .envs(cli::child_env(
                std::env::vars(),
                tool,
                &extra_path,
                Os::MacOs,
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                FacadeError::Rewrite(format!("couldn't start {}: {error}", cli::product(tool)))
            })?;
        let stdin = child.stdin.take();
        let input = prompt.stdin;
        let writer = thread::spawn(move || {
            // A CLI that exits early closes stdin; its exit status says what went wrong.
            let _ = stdin.map(|mut stdin| stdin.write_all(input.as_bytes()));
        });
        let stdout = reader(child.stdout.take());
        let stderr = reader(child.stderr.take());
        let outcome = self.wait(&mut child, started, cancel);
        let _ = writer.join();
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        tracing::info!(
            engine = tool.id(),
            ms = started.elapsed().as_millis(),
            ok = matches!(outcome, Ok(true)),
            "cli rewrite"
        );
        if !outcome? {
            return Err(self.failure(cli::classify(&format!("{stdout}\n{stderr}"))));
        }
        let raw = cli::answer(tool, &stdout, fs::read_to_string(&answer_file).ok());
        clean_output(&raw, text).map_err(rewrite_error)
    }

    /// Waits for the child to exit; returns whether it succeeded. Kills it on Esc or
    /// when the timeout runs out.
    fn wait(&self, child: &mut Child, started: Instant, cancel: &AtomicBool) -> Result<bool> {
        loop {
            if let Some(status) = child.try_wait().map_err(rewrite_error)? {
                return Ok(status.success());
            }
            let stop = if cancel.load(Ordering::Relaxed) {
                Some(FacadeError::Cancelled)
            } else if started.elapsed() > self.timeout {
                Some(self.failure(Failure::TimedOut))
            } else {
                None
            };
            if let Some(error) = stop {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            thread::sleep(POLL);
        }
    }

    fn failure(&self, failure: Failure) -> FacadeError {
        FacadeError::Rewrite(cli::message(&self.model, failure))
    }
}

/// Reads a pipe to the end on its own thread, so a chatty child can't block on a full
/// pipe while fluentb waits for it.
fn reader(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_OUTPUT).read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Finds `tool`'s executable: the configured path, then `PATH`, then the usual install
/// folders.
pub fn locate(tool: CliTool, configured: Option<&Path>) -> Option<PathBuf> {
    let path = std::env::var("PATH").ok();
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let candidates = cli::candidates(
        tool,
        Os::MacOs,
        configured,
        path.as_deref(),
        home.as_deref(),
    );
    cli::find(&candidates, is_executable)
}

/// The CLIs installed on this machine.
pub fn detect(config: &Rewrite) -> Vec<CliTool> {
    CliTool::ALL
        .into_iter()
        .filter(|tool| locate(*tool, config.cli_path(*tool).map(PathBuf::as_path)).is_some())
        .collect()
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

/// Whether the user already agreed to send text to `tool`'s provider.
pub fn consented(config_path: Option<&Path>, tool: CliTool) -> bool {
    config_path.is_some_and(|path| cli::consent_marker(path, tool).exists())
}

/// Asks the user, in a dialog, whether to send text to `tool`'s provider, and
/// remembers a yes. Returns whether they agreed.
pub fn ask_consent(config_path: Option<&Path>, tool: CliTool) -> bool {
    let script = applescript::confirm_dialog(
        "fluentb",
        &cli::consent_question(tool),
        &cli::consent_button(tool),
        "Cancel",
    );
    let agreed = Command::new("osascript")
        .args(["-e", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if agreed {
        let saved = config_path
            .ok_or_else(|| "couldn't find the config folder (is HOME set?)".to_owned())
            .and_then(|path| {
                fs::write(cli::consent_marker(path, tool), "").map_err(|error| error.to_string())
            });
        if let Err(reason) = saved {
            notify::show(&format!(
                "Couldn't remember your choice, so fluentb will ask again next time: {reason}"
            ));
        }
    }
    agreed
}

/// A private, empty working folder for the CLI, so it loads no project files such as
/// `CLAUDE.md` or `AGENTS.md`. Removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path =
            std::env::temp_dir().join(format!("fluentb-rewrite-{}-{nanos}", std::process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(rewrite_error)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rewrite_error(error: impl std::fmt::Display) -> FacadeError {
    FacadeError::Rewrite(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    /// Needs Claude Code installed and logged in, and sends a sample sentence to
    /// Anthropic; run with `cargo test -- --ignored rewrites_with_claude`.
    #[test]
    #[ignore = "needs Claude Code installed and logged in; sends text to Anthropic"]
    fn rewrites_with_claude() {
        let model = CliModel {
            tool: CliTool::Claude,
            model: Some("haiku".into()),
        };
        let rewriter = CliRewriter::new(model, &Config::defaults(Os::MacOs).rewrite);

        let text = rewriter
            .rewrite(
                "i has went to the store yesterday and buyed some apple",
                &AtomicBool::new(false),
            )
            .unwrap();

        assert!(text.to_lowercase().contains("store"), "{text}");
        assert!(!text.contains("buyed"), "{text}");
    }

    #[test]
    fn a_missing_cli_fails_with_a_clear_message() {
        let model = CliModel {
            tool: CliTool::Codex,
            model: None,
        };
        let rewriter = CliRewriter {
            configured: Some("/nonexistent/codex".into()),
            ..CliRewriter::new(model.clone(), &Config::defaults(Os::MacOs).rewrite)
        };

        // Only meaningful where Codex isn't installed.
        if locate(CliTool::Codex, None).is_none() {
            assert_eq!(
                rewriter.rewrite("hi", &AtomicBool::new(false)),
                Err(FacadeError::Rewrite(cli::message(
                    &model,
                    Failure::NotInstalled
                )))
            );
        }
    }

    #[test]
    fn the_temp_dir_is_private_and_removed() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().to_path_buf();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );

        drop(dir);

        assert!(!path.exists());
    }
}
