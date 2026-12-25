# agy 1.5.30's output, as `tests/adapters/antigravity.rs` hears it

Each file holds what the real `agy` 1.5.30 printed (`~/.local/opt/agy-1.5.30/antigravity`, the release
`build/harness.toml` pins), byte for byte. They were recorded on macOS, each call with a fresh `HOME` holding the agent
and settings files `src/antigravity.rs` writes, `AGY_CLI_DISABLE_AUTO_UPDATE=true`, `SSH_TTY=file`, an empty work
folder, and the stdin line `{"message":{"content":"Summon: M-1"},"event":"user"}`. Without the first variable agy
replaces its own file with the newest release; without the second it looks for a sign-in in the keychain.

| file | command | exit |
|---|---|---|
| `signed-out.stdout`, `signed-out.stderr` | `antigravity --agent red-team --model gemini-4-neon-high …` with no sign-in | 1 |
| `status.stderr` | `antigravity login --status` with no sign-in | 1 |
| `lost.stdout`, `lost.stderr` | `antigravity --conversation 0b4cd6a8-0000-4000-8000-000000000000 --agent red-team …` | 1 |

`…` is the rest of the summon's flags: `--mode accept-edits --dangerously-skip-permissions --input-format stream-json
--output-format stream-json`. agy looks up a resumed conversation before its sign-in only when `GEMINI_API_KEY` is
set, so `lost` ran with `GEMINI_API_KEY=mock-key`. A turn that runs needs a signed-in account, so no turn's own lines
are recorded.

agy 1.6.4 prints the same for each of these calls, `duration_seconds` aside, and takes each of the adapter's flags.

`usage.json` has the form of `antigravity usage --json`'s answer, on one line, with made-up times and shares: the
Gemini group spent its weekly limit, which turns its 5-hour limit off, and the Claude and GPT group used none.
