# M11 — Rewrite with Claude Code or Codex

**Status:** In review (manual checklist pending)

## Summary

Many fluentb users already have an AI coding CLI installed: Anthropic's Claude Code (`claude`) or OpenAI's Codex (`codex`). When one is installed, let the user choose it as the rewrite engine instead of the local llama.cpp model, and choose which model it uses (`claude-opus`, `claude-sonnet`, …). fluentb runs the CLI as a child process in non-interactive mode, sends it the selected text, and inserts the result exactly as it does with a local rewrite.

**This is the only exception to "user text never leaves the machine".** These CLIs send the text to Anthropic or OpenAI under the user's own account. So the option is strictly opt-in: it is never the default, never picked by `auto`, and never switched on without the user explicitly choosing it. Dictation audio is not affected and always stays on the device.

## Goals

- A user with `claude` or `codex` installed can pick it, and a model, from the tray menu or `config.toml`.
- Rewrites from a cloud model are higher quality than the small local models, with no API key handling in fluentb: the CLI's own login is used.
- The local engine stays the default, and the privacy guarantee holds for everyone who doesn't opt in.
- Every existing rewrite safeguard still applies: length check, output cleaning, replacing only the unchanged selection, Esc to cancel, and logs with no text in them.

## Non-goals

- Calling the Anthropic or OpenAI APIs directly, or storing API keys in fluentb. The CLI owns authentication, billing and model access.
- Installing, updating or logging in to the CLIs. fluentb only detects them.
- Sending dictation audio or transcripts anywhere. Dictation stays local.
- Falling back from a CLI engine to the local model automatically (see Open questions).
- Agentic features: the CLI is used as a plain text-in, text-out model with every tool turned off.

## User stories

- As a user with Claude Code installed, I open "Rewrite model ▸", pick "Claude Sonnet (cloud)", confirm once that my text will be sent to Anthropic, and from then on Rewrite uses Sonnet.
- As a user with Codex installed, I set `model = "codex"` in `config.toml` and Rewrite uses Codex's default model.
- As a user without either CLI, I see no cloud options and nothing changes.
- As a privacy-conscious user, I never get a cloud engine unless I choose one, and the menu always shows when one is active.
- As a user on a plane with a cloud engine selected, Rewrite tells me the service is unreachable and suggests switching to a local model. My original text is untouched.

## Requirements

### Functional

1. **Detection**
   - At startup and whenever the rewrite menu opens, look for the `claude` and `codex` executables.
   - A menu-bar app started from Finder or a LaunchAgent doesn't inherit the shell's `PATH`, so search, in order: an explicit path from config (`rewrite.claude_path`, `rewrite.codex_path`), the `PATH` fluentb received, then well-known install folders: `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`, `~/.npm-global/bin`, `~/.bun/bin` and `~/.volta/bin` on macOS. The candidate list is a pure function of `Os` and the home folder.
   - Detection only checks that an executable file exists. It doesn't run the CLI, so detecting never sends anything.
   - Detection is a `Facade` method (`detect_rewrite_clis() -> Vec<CliEngine>`). It goes through the facade because it touches the file system and each OS has different paths. An OS that can't support it returns an empty list.

2. **Model names** — `[rewrite] model` accepts these values alongside the local models:

   | Config value | Engine | Passed to the CLI | Shown in the menu |
   | --- | --- | --- | --- |
   | `claude-opus` | Claude Code | `--model opus` | Claude Opus (cloud) |
   | `claude-sonnet` | Claude Code | `--model sonnet` | Claude Sonnet (cloud) |
   | `claude-haiku` | Claude Code | `--model haiku` | Claude Haiku (cloud) |
   | `claude-fable` | Claude Code | `--model fable` | Claude Fable (cloud) |
   | `claude` | Claude Code | no `--model`; the CLI's default | Claude, default model (cloud) |
   | `claude:<model-id>` | Claude Code | `--model <model-id>`, e.g. `claude:claude-sonnet-5-5` | Claude `<model-id>` (cloud) |
   | `codex` | Codex | no `-m`; the CLI's default | Codex, default model (cloud) |
   | `codex:<model-id>` | Codex | `-m <model-id>` | Codex `<model-id>` (cloud) |

   - The `claude-*` names map to Claude Code's aliases, which always point at the latest model of that family (today Opus 5.5, Sonnet 5.5, Haiku 5.5 and Fable 5.2). So fluentb needs no update when a new model ships. `claude:<model-id>` pins an exact model.
   - A `<model-id>` is passed through unchanged. It must be 1–64 characters of `[A-Za-z0-9._-]` so it can never become a separate CLI flag. Anything else is a config warning and falls back to the default, as for any invalid value.
   - The parser stays pure and never fails: `RewriteModel` becomes an enum with `Local(LocalModel)` and `Cli(CliModel)` variants, and `CliModel` holds the engine and an optional model id.
   - `auto` never resolves to a CLI engine.

3. **Opt-in consent**
   - The first time a cloud engine is selected, from the menu or by a config change, fluentb shows a dialog: "Rewrite will send the text you select to Anthropic (or OpenAI) using your Claude Code (or Codex) account. Dictation stays on this Mac." with the buttons **Use Claude** and **Cancel**.
   - Consent is stored per engine in a `cloud_rewrite_consent` marker, like `first_run_complete`. Without consent, a config that names a cloud engine falls back to the local default and notifies why. It never sends text unconfirmed.
   - The consent dialog is a new `Facade` method (`confirm(Prompt) -> bool`).

4. **Tray menu**
   - "Rewrite model ▸" gains a "Cloud" section below the local models, listing the named models (Opus, Sonnet, Haiku, Fable, and the default) for each detected CLI.
   - If neither CLI is detected, the section isn't shown.
   - A pinned `claude:<id>` or `codex:<id>` from config appears as an extra checked item.
   - While a cloud engine is active, the status line says so, e.g. "Rewrite: Claude Sonnet (cloud)", so it's never active without being visible.
   - Choosing an item updates `config.toml` with `config::set_string`, as for local models.

5. **Running a rewrite**
   - The prompt comes from the same pure `rewrite::prompt` rules as the local engine: style rules and worked examples, rendered as a system prompt plus one user message instead of a chat template.
   - The user's text is written to the child's **stdin**, never placed in argv, because other processes on the machine can read argv through `ps`.
   - **Claude Code** command line (built by a pure function, verified against Claude Code 2.1):

     ```
     claude -p --model <alias> --output-format text \
       --tools "" --strict-mcp-config --no-session-persistence \
       --setting-sources "" --system-prompt "<fluentb rewrite rules>"
     ```

     - `--tools ""` turns off every tool, so the model can't run commands or read files.
     - `--strict-mcp-config` with no `--mcp-config` loads no MCP servers.
     - `--no-session-persistence` keeps the text out of Claude Code's saved session history.
     - `--setting-sources ""` ignores the user's and project settings and hooks.
     - Check that login still works with `--setting-sources ""` and, if it's needed, `--bare`. If it doesn't, drop that flag and rely on the empty working folder.

   - **Codex** command line: `codex exec --sandbox read-only --skip-git-repo-check -m <model> -` with the prompt on stdin. Codex isn't installed on the machine this spec was written on, so verify each flag against the installed version (and whether `--ephemeral` or an equivalent keeps sessions from being saved) before building it.
   - The child runs in a fresh empty temporary folder, so no `CLAUDE.md`, `AGENTS.md` or repository is loaded, and with a minimal environment: `HOME`, `PATH`, `USER`, `LANG` and what the CLI needs for login, nothing else.
   - The result is stdout. It goes through `output::clean_output` and the runaway check (over 3× the input) like local output. `check_length` applies before sending, with the same `max_characters` limit.
   - **Timeout:** `rewrite.cli_timeout_seconds`, default 30. When it runs out, the child is killed and the user is told "Claude didn't answer in time".
   - **Cancel:** Esc kills the child process (SIGTERM, then SIGKILL after 1 s) and returns `FacadeError::Cancelled`, like the local engine.

6. **Errors** — map each failure to a notification, never showing stderr text:

   | Failure | Notification |
   | --- | --- |
   | Executable missing (uninstalled since detection) | "Claude Code isn't installed any more. Switched to the local model." The setting goes back to the local default. |
   | Not logged in | "Log in to Claude Code first (run `claude` in Terminal)." |
   | Offline or service unreachable | "Couldn't reach Claude. Check your connection or switch to a local model." |
   | Usage limit reached | "Claude usage limit reached." |
   | Non-zero exit, other | "Rewrite with Claude failed." |
   | Timeout | "Claude didn't answer in time." |

   Telling these apart may need `--output-format json` (its `is_error` and subtype fields) instead of `text`. Decide while building, from what the CLI reports.

7. **Model status** — a CLI engine has no download. It is `Ready` when detected and `Missing` otherwise, so the existing gating holds back the Rewrite hotkey with "Claude Code not found" instead of "still downloading". The local model's idle unload (`residency`) doesn't apply. Switching to a cloud engine unloads a loaded local model at once, to free its memory.

### Non-functional

- **Privacy**
  - The text goes only to the CLI's stdin. fluentb itself opens no new network connections; the update check and model downloads stay the only network code in fluentb.
  - Never log the prompt, the selection, stdout or stderr. Log only the engine, the model name, the duration, the exit status and the error kind. Extend the M7 log-redaction test to the CLI path.
  - Update the product docs (README, onboarding text) to say plainly that cloud rewrite is optional and sends the selection to the chosen provider.
- **Latency:** not under fluentb's control. Target ≤ 5 s for a 500-character paragraph with `claude-haiku` or `claude-sonnet` on a normal connection; document what was measured. CLI start-up time counts, so measure it separately.
- **Platforms:** detection paths and process handling are per-OS (`Facade`). Command-line building, model-name parsing and error mapping are pure, OS-neutral functions, tested on every runner. Windows and Linux implement detection when M9 and M10 land; until then their adapters return an empty list.
- **Dependencies:** `std::process` only. No HTTP or SDK crate.

## Design notes

- **Why the CLI and not the API:** users who already pay for Claude Code or Codex get the feature with no key, account or billing setup, and fluentb stays free of network code and secrets. The cost is less control: there's no token limit or temperature, and errors are coarser, which is why the timeout, `clean_output` and the runaway check matter.
- **Core changes:** none to `transition::next`. The core still emits `Effect::Rewrite`; the facade routes it to llama.cpp or a CLI according to the config. The consent dialog and detection are new effects with results fed back as events, so they are tested through `FakeFacade`.
- **Pure modules:** `rewrite::cli` builds the argv for each engine and model, maps an exit status and the JSON or stderr kind to an error kind, and lists detection candidates. Process spawning, killing and reading stay in the adapter.
- **Prompt reuse:** `rewrite::prompt` grows a renderer that produces `(system, user)` strings from the same rules and examples, so local and cloud rewrites behave alike. Check it with the `eval/rewrite/` run (add `claude-sonnet` and `claude-haiku` as candidates there, run manually, results to `RESULTS.md`).

## Testing

- Pure tests:
  - Parsing every new `model` value, including invalid model ids (`claude:--tools`, empty, too long) and how `Display` writes them back.
  - The argv for every engine and model, checking that the text never appears in argv and that the tool, MCP and session-persistence flags are always present.
  - Error mapping for each failure in the table.
  - Detection candidates for each `Os`.
- `FakeFacade` tests:
  - consent given, refused, and not yet asked;
  - a rewrite through a CLI engine succeeding, timing out, being cancelled and failing;
  - the CLI disappearing between detection and use;
  - the status line showing the cloud engine.
- An `#[ignore]` integration test that runs a real `claude -p` rewrite when `claude` is on `PATH` and logged in (skipped otherwise), and one for `codex`.
- Log redaction: marked text through the CLI path never appears in the logs.

## Acceptance criteria

- [ ] With `claude` installed, "Rewrite model ▸ Cloud" lists the Claude models; without it, no cloud section appears.
- [ ] Choosing a cloud model asks for consent once; refusing keeps the local model.
- [ ] Rewrite with `claude-sonnet` replaces the selection in Slack, Gmail, VS Code and Notes.
- [ ] Esc during a cloud rewrite kills the CLI process and inserts nothing.
- [ ] With Wi-Fi off, a cloud rewrite fails with a clear notification and the original text is intact.
- [ ] No rewrite text appears in fluentb's logs or in Claude Code's session history.
- [ ] The same works with `codex`.
- [x] Coverage stays ≥ 95%.

## Implementation notes

Decisions made while building M11, where they differ from the plan above:

- **No new `Facade` methods.** Choosing a model from the menu was already handled inside the adapter (`MenuAction::SelectModel`), so `MenuAction::SelectCli` is too. Detection and the consent dialog are adapter code (`platform/macos/cli_rewriter.rs`) built on the pure `rewrite::cli`. The only core change is `ModelStatus::Unavailable(reason)`.
- **No silent fallback to a local model.** When the config names a CLI engine that isn't installed, or that the user hasn't agreed to yet, fluentb doesn't fall back to the local default, because that would quietly start a 1.1 GB download. The rewrite status is `Unavailable` instead, and the Rewrite hotkey answers with the reason: "Claude Code wasn't found…", or "…needs your OK first: choose Claude Sonnet again from the Rewrite model menu". A CLI that disappears after startup makes the rewrite fail with the same "wasn't found" message.
- **Visible indicator:** while a cloud engine is active, the menu's hotkey line reads "Rewrite: ⇧⌘R — Claude Sonnet (cloud)", instead of the status line, which changes with every recording.
- **Detection** runs at startup and whenever a cloud model is chosen, not when the menu opens (the tray crate has no menu-opened event).
- **Stopping:** Esc and the timeout kill the CLI process (`Child::kill`, SIGKILL), with no SIGTERM first. The CLI holds no state worth saving.
- **Consent:** an `osascript` `display dialog` with "Cancel" and "Use Claude" buttons. A yes is stored as `cloud_rewrite_consent_<tool>` next to the config. Refusing leaves the engine unchanged and resets the menu's check mark.
- **Child process:**
  - It runs in a fresh `0700` temporary folder that is removed afterwards.
  - Its environment has only the login, locale, proxy, certificate and `ANTHROPIC_`/`CLAUDE_`/`OPENAI_`/`CODEX_` variables (`cli::child_env`).
  - `PATH` starts with the executable's folder, so an npm-installed CLI finds `node`.
  - For Claude Code, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and `DISABLE_AUTOUPDATER=1` keep it from making other network calls.
- **Checked against Claude Code 2.1.325:**
  - The planned flags work as written, including `--setting-sources ""` with an existing login and a stripped environment, and the `haiku` alias.
  - A short rewrite takes about 3 s with `claude-haiku`.
  - Errors are printed on **stdout**, with exit code 1 (for example "Not logged in · Please run /login"), so `cli::classify` reads stdout and stderr together, and `--output-format text` was enough.
  - The `#[ignore]` test `rewrites_with_claude` passes.
- **Codex** uses `codex exec --sandbox read-only --skip-git-repo-check --color never --output-last-message <file> [-m <model>] -`, with the whole prompt on stdin. It is still unverified, because Codex isn't installed on the development machine. Whether it saves sessions under `~/.codex` is also unchecked.
- **Not done:** `claude-sonnet` and `claude-haiku` weren't added to the `eval/rewrite/` run.

## Manual checklist

- [ ] With `claude` installed, "Rewrite model ▸" shows the Cloud section; with it renamed away and fluentb restarted, it doesn't.
- [ ] Choosing "Claude Sonnet (cloud)" shows the consent dialog; Cancel keeps the local model checked; "Use Claude" switches, and the hotkey line says "(cloud)".
- [ ] After a restart, the cloud engine is still selected and no dialog appears.
- [ ] Rewrite with `claude-sonnet` replaces the selection in Slack, Gmail, VS Code and Notes.
- [ ] Esc during a cloud rewrite stops it and inserts nothing; `ps` shows no leftover `claude` process.
- [ ] With Wi-Fi off, a cloud rewrite says it couldn't reach Claude and leaves the text alone.
- [ ] Deleting `cloud_rewrite_consent_claude` and restarting makes Rewrite say it needs your OK first.
- [ ] The log has `cli rewrite` lines with timings only, and `~/.claude/projects` has no new session.
- [ ] The same with `codex`.

## Open questions

- If a cloud rewrite fails (offline, limit reached), should fluentb fall back to the local model automatically, as an opt-in `rewrite.fallback_to_local`? That would quietly download and load a 1 GB model the user may not want.
- Should Codex get named shortcuts like the Claude ones (e.g. `codex-mini`)? That needs a stable list of Codex model aliases. Until then, `codex:<model-id>` covers it.
- Should the selection limit (`max_characters`) be higher for cloud engines, which handle long text well?
- Should "dictate then rewrite" (M5 open question) be allowed with a cloud engine, given that it would send every transcript off the machine?
