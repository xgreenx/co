# agy 1.5.29's output, as `tests/antigravity.rs` hears it

Each file holds what the real `agy` 1.5.29 printed (`~/.local/opt/agy-1.5.29/antigravity`, the release
`build/harness.toml` pins), byte for byte. They were recorded on macOS with `HOME` set to one fresh folder holding the
agent and settings files `src/antigravity.rs` writes, `AGY_CLI_DISABLE_AUTO_UPDATE=true`, the work folder an empty
one, and the stdin line `{"message":{"content":"Summon: M-1"},"event":"user"}`.

| file | command | exit |
|---|---|---|
| `signed-out.stdout`, `signed-out.stderr` | `antigravity --agent red-team --model gemini-4-neon-high …` with no sign-in | 1 |
| `status.stderr` | `antigravity login --status` with no sign-in | 1 |
| `lost.stdout`, `lost.stderr` | `antigravity --conversation 0b4cd6a8-0000-4000-8000-000000000000 --agent red-team …` | 1 |

`…` is the rest of the summon's flags: `--mode accept-edits --dangerously-skip-permissions --input-format stream-json
--output-format stream-json`. agy looks up a resumed conversation before its sign-in only when `GEMINI_API_KEY` is
set, so `lost` ran with `GEMINI_API_KEY=mock-key`. A turn that runs needs a signed-in account, so no turn's own lines
are recorded.

`usage.json` has the form of `antigravity usage --json`'s answer, on one line, with made-up times and shares: the
Gemini group spent its weekly limit, which turns its 5-hour limit off, and the Claude and GPT group used none.
