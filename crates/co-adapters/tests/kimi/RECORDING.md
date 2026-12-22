# Kimi 2.10.0's output, as `tests/kimi.rs` hears it

Each file holds what the real `kimi` 2.10.0 printed (`~/.local/opt/kimi-code-2.10.0/kimi`, the release
`build/harness.toml` pins), byte for byte but for two made-up values, below. They were recorded on macOS with `HOME` set to one fresh folder, the
environment `src/kimi.rs` sets, and the work folder an empty one.

| file | command | exit |
|---|---|---|
| `new.stdout` | `kimi --output-format stream-json -m mock/m -p "Summon: M-1"` | 0 |
| `resume.stdout` | `kimi --output-format stream-json -m mock/m -S <a session it started> -p "Summon: M-2"` | 0 |
| `lost.stderr` | `kimi --output-format stream-json -m mock/m -S session_0b4cd6a8-0000-4000-8000-000000000000 -p "Summon: M-2"`, its stderr | 1 |
| `limit.stdout`, `limit.stderr` | as `resume.stdout`, with the model answering 429 | 1 |
| `failed.stdout`, `failed.stderr` | as `resume.stdout`, with the model answering 500 | 1 |

Each case keeps the streams its test hears; the folder a `See log:` line names and the `delay_ms` numbers are made
up. `.kimi-code/SYSTEM.md` held a card, and `.kimi-code/config.toml` named a model on loopback, which needs no
sign-in:

```toml
default_model = "mock/m"

[providers.mock]
type = "openai"
base_url = "http://127.0.0.1:<port>/v1"
api_key = "mock-key"

[models."mock/m"]
provider = "mock"
model = "m"
max_context_size = 100000
```

The model is a small HTTP server standing in for OpenAI's chat completions. It answers `GET /v1/models` with the one
model `m`, and each `POST /v1/chat/completions` over SSE with one chunk carrying the text `ok`, one with
`finish_reason` `stop`, and `[DONE]`. For `limit` it answers each POST with status 429, and for `failed` with 500, each
with the body `{"error": {"message": "mock <status>", "type": "mock"}}`. Kimi tries a refused call 10 times in all,
over about two and a half minutes, before the turn fails.

`usage.json` and `usage-signed-out.json` are built, not recorded: the answers of `kimi web`'s `/api/v1/oauth/usage`
route by the shape its `/usage` panel reads in Kimi 2.10.0, the plan's quota and the answer a member with no sign-in
gets. The launcher's first read logs the real answer once, which replaces them.
