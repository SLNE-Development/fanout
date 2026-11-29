# fanout-cli

The `fanout` binary: Hub commands from the command registry, local media tools (no Hub needed) and
`fanout mcp`, a local MCP server over stdio for Claude Desktop and Claude Code. User-facing messages are
German; subcommands and flags are English.

```sh
cargo run -p fanout-cli -- --help
```

Building needs the same toolchain as `crates/transcribe` (cmake, libclang).

## Login

| Command | What it does |
|---|---|
| `fanout login <hub>` | Browser login via the Hub's OAuth server (dynamic client registration, loopback redirect `http://127.0.0.1:<port>/callback`, PKCE S256). The result is an **agent token** bound to the user; access tokens are refreshed automatically (refresh tokens rotate). |
| `fanout login <hub> --token` | Paste a token created in Studio (Einstellungen → Claude verbinden) or `POST /api/me/tokens`. Prompts when no value is given. |
| `fanout logout` / `fanout whoami` | Forget the login / show hub, user and token kind. |

The login is stored in the OS credential store (`keyring`, service `de.fanout.cli`, account `hub-session`),
never in a file. `FANOUT_HUB_URL` + `FANOUT_TOKEN` override it (CI, scripts); `FANOUT_NO_KEYRING=1`
disables the store.

## Hub commands

Generated at runtime from `GET /api/commands`:

- `fanout commands [prefix] [--schema]` lists what the token may use.
- `fanout run <name> [--json '{…}' | --json @input.json] [--arg key=value …] [--reason …] [--raw]` runs one
  (`post.list` or `post_list`). Values of `--arg` are parsed as JSON when possible.
- Shortcuts: `fanout post list|get|create|schedule`, `fanout calendar [--next-week]`, `fanout stats`,
  `fanout proposals`, `fanout channels`, `fanout upload <file> [--asset]` (streamed, with progress; duration and
  size are probed with ffmpeg when available).

Output is a table by default and JSON with `--json` (`--raw` for `run`). With an agent token, risky commands
print the proposal they created instead of a result.

## Local tools

`fanout media probe|analyze|beats|frames|render|make-video` (`make-video` = clips → best moments → own music →
beat-synced cut → optional subtitles/SFX → project + render, see `docs/roadmap/make-video.md`), `fanout transcribe <file> [--model small] [--srt] [--vtt] [--ass]`,
`fanout cuts <file>`, `fanout ai caption|chapters|highlights` (local LLM via `fanout-localai`),
`fanout synth presets|preset|render|sfx|docs`, `fanout ffmpeg install|status`, `fanout models list|download`,
`fanout config show|allow-folder|disallow-folder|ffmpeg|localai|whisper-model`.

Directories are the Studio's (`fanout_connect::paths`): ffmpeg in `<data>/bin`, whisper models in
`<data>/models`, settings in `<data>/cli.json`, results in `<cache>/cli/…`. Transcripts are cached per file,
model and language in `<cache>/cli/transcripts`.

## MCP server

`fanout mcp` speaks MCP over stdio (rmcp, same version as the Hub). Register it with
`fanout mcp install-claude-desktop` (merges `mcpServers.fanout` into `claude_desktop_config.json`, backup + diff,
asks before writing) or `claude mcp add fanout -- fanout mcp` (`fanout mcp claude-code` prints the exact line).

- **Hub tools**: every non-human-only command of the catalog, named like on the Hub's `/mcp`
  (`post_create`, `calendar_list`, `proposal_get` …), with `approval_note` on tools that may need approval.
  Only offered when the stored token is an agent token (`fanout_agt_…`, `fanout_mcp_…`), so the approval gate
  always applies.
- **Local tools**: `fanout_status`, `media_probe`, `media_analyze`, `media_beats`, `media_frames` (returns the
  frames as images), `transcribe`, `cut_suggestions`, `render_project` (burns in `subtitles` with `burn_in`), `make_video`, `upload_file`, `create_draft_from_file`,
  `synth_docs`, `synth_presets`, `synth_instantiate_preset`, `synth_render`, `synth_sfx`.
- **File access** follows `fanout_media::SourcePolicy::restricted`: inputs and outputs must be inside folders
  allowed with `fanout config allow-folder <path>` or the cache dir (default: no folder). Paths are
  canonicalised (no `..`/symlink escapes), URLs, UNC and device paths are rejected, and existing files outside the
  cache are never overwritten. Agents cannot change the list – only the user in a terminal.

## Tests

```sh
cargo test -p fanout-cli
```

`tests/mcp_stdio.rs` starts the real binary and performs the MCP handshake (`initialize`, `tools/list`,
`tools/call`) against a mock Hub; `tests/cli_hub.rs` runs the CLI against the mock. Nothing touches the
keyring or a real Hub.

Release artifacts for the CLI are not built yet (planned with the Studio release).
