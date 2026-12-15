# `herdr-core` (`hc`) Framed Wire Protocol & Socket Discovery Spec

Source: extracted from `herdrdev/herdr-core` (v0.1.23) + `reference/hc.openrpc.json`.

## 1. Socket / Named Pipe Path Resolution
- Session name: `HC_SESSION` env var (trimmed; defaults to `"default"`).
- Config path: `XDG_CONFIG_HOME` (or `~/.config` on Unix, `%APPDATA%` on Windows) `/herdr-core/config.toml` (optional `socket = "..."` field).
- State dir: `XDG_STATE_HOME` (or `~/.local/state` on Unix, `%LOCALAPPDATA%` on Windows) `/herdr-core/<session>`.
- Unix socket path:
  - `HC_SOCKET` env var (if non-empty), else `config.socket`, else:
  - `run = XDG_RUNTIME_DIR` (if set & non-empty) else `/run/user/<uid>` (if dir exists), yielding `run/herdr-core/<session>.sock`;
  - fallback if neither exists: `<state>/<session>.sock`.
- Windows named pipe path:
  - `HC_SOCKET` env var, else `config.socket`, else `\\.\pipe\herdr-core-<alnum_USERNAME>-<session>.sock`.
- Sidecar auto-start: if socket is not listening, discover `hc` / `herdr-core` binary (explicit `--hc-bin` / `HC_BIN` / bundled sidecar next to `current_exe()` or macOS `../Helpers/hc` / `~/.local/bin/{hc,herdr-core}` / `PATH`) and run `<hc> server start` (preserving `HC_SESSION`/`HC_SOCKET`/`XDG_STATE_HOME` if set), then connect.

## 2. Framed Mode Handshake & Wire Format
1. Connect over Unix stream (or Windows named pipe).
2. On channel 0 (line-delimited JSON-RPC before framed mode starts), send:
   `{"jsonrpc":"2.0","id":1,"method":"hello","params":{"framed":true}}\n`
3. Wait for the single newline-terminated JSON-RPC `hello` response line.
4. Immediately after that `\n`, both sides speak binary frames:
   `[channel: u32 LE][kind: u8][len: u32 LE][payload: [u8; len]]` (9-byte header, `MAX_PAYLOAD = 16 MiB`).

### Frame Kinds
- `DATA = 0`: UTF-8 JSON-RPC 2.0 message on `channel == 0` (no trailing newline required, one JSON message per frame); raw terminal bytes on attach `channel > 0`.
- `CREDIT = 1`: `u32 LE` byte count consumed by receiver on `channel > 0` (`WINDOW = 256 * 1024`). Send `CREDIT` promptly as `DATA` frames are consumed so the server never stalls or drops output.
- `CLOSE = 2`: `channel` closed (JSON reason from core, empty payload from client).
- `RESIZE = 3`: `[cols: u16 LE][rows: u16 LE]` (4 bytes) — viewer -> core, or core -> observer.
- `FOCUS = 4`: `[1]` (gained) or `[0]` (lost) (1 byte) — viewer -> core.
- `FACTS = 5`: JSON `Display` facts (`{"fg":"#rrggbb","bg":"#rrggbb","cursor":"#rrggbb","cell":[w,h]}`) — viewer -> core.
- `AUTOMATIC_INPUT = 6`: terminal-generated DA/OSC replies (not human activity) — viewer -> core.
- `SIZE_CONTROL = 7`: `[cols: u16 LE][rows: u16 LE][flags: u8]` (5 bytes; `flags & 1 != 0` means this viewer leads terminal size) — core -> viewer.

## 3. Attach Stream Lifecycle
- Call `terminal.attach` RPC on channel 0 (`{"terminal": "t7", "cols": ..., "rows": ..., "history": ..., "observe": false, "resize_notifications": true, "size_control": true, "display": {...}}`).
- Result returns `{"channel": <u32>, ...}` (check exact schema in `reference/hc.openrpc.json`).
- Subsequent `DATA` / `SIZE_CONTROL` / `CLOSE` frames with `frame.channel == channel` belong to that attach stream.
- Send user keyboard/paste bytes via `DATA` frames on `channel`, resize via `RESIZE`, focus via `FOCUS`, and close via `CLOSE` (empty payload).
