# Codex 0.177.4's output, as `fake.rs` replays it

Each file holds what the real `codex` 0.177.4 printed (`~/.local/opt/codex-0.177.4/codex`, the release
`build/harness.toml` pins), byte for byte. They were recorded on macOS in one fresh `CODEX_HOME`, with `HOME` set to
an empty folder, so the login shell Codex runs a command in loads no profile.

| file | command | exit |
|---|---|---|
| `new-thread.jsonl` | `codex exec --json … "run the probe command"` | 0 |
| `resume.jsonl` | `codex exec --json … resume <its thread_id> "second prompt"` | 0 |
| `limit.jsonl` | `codex exec --json … resume <its thread_id> "please hit-limit now"` | 1 |
| `lost.stderr` | `codex exec --json … resume 0199aaaa-0000-7000-8000-000000000000 x`, its stderr | 1 |
| `version.stdout` | `codex --version`, its stdout | 0 |
| `signed-out.stderr` | `codex login status` on an empty `CODEX_HOME`, its stderr | 1 |
| `signed-in.stderr` | `codex login status` after `printf sk-dummy-not-a-key \| codex login --with-api-key`, its stderr | 0 |

`…` is `--skip-git-repo-check -m gpt-6.3-astra -s danger-full-access -c 'approval_policy="never"'`, the sign-in store,
`AGENTS.md`, update, analytics, feedback, otel and features switches of `src/codex.rs`, and a model provider on
loopback: `-c 'model_provider="mock"'` and
`-c 'model_providers.mock={name="mock",base_url="http://127.0.0.1:<port>/v1",wire_api="responses"}'`. The provider
needs no sign-in. It stands in for the Responses API and answers each `POST /v1/responses` over SSE with
`response.created`, one `response.output_item.done` and `response.completed`, using fixed usage: input 1234, of
which 200 cached, and output 56. The item it sends depends on the request:

- **No tool output among the last input items:** a `custom_tool_call` to the code-mode tool `exec` with the input
  `const r = await tools.exec_command({cmd: "echo probe-ran > probe.txt"}); text(JSON.stringify(r));`. Codex runs the
  command through `codex-code-mode-host`.
- **A tool output among them:** an assistant `message` with the text `done`.
- **A body holding `hit-limit`:** status 429, with no SSE, and the body
  `{"error": {"type": "usage_limit_reached", "message": "You have hit your usage limit", "plan_type": "plus",
  "resets_at": <now + 3600>}}`.

`rate-limits.json` is built, not recorded: the answer of `codex app-server` to `account/rateLimits/read` by the shape
of Codex 0.177.4's app-server protocol, a 5-hour and a weekly window with their resets in seconds since 1970. The
launcher's first read logs the real answer once, which replaces it.

## A new release

`co` starts the release that `RELEASE` in `src/codex.rs` names and refuses every other one. Before that name changes, the new
release passes the trial of the patch tool, which needs no sign-in and asks no service:

```sh
cargo build -p co-adapters --example patch_tool
target/debug/examples/patch_tool <the new release's codex>
```

Run it under an account that holds no credentials: nobody has tried the release yet, and it may read what that account can.

It starts the release with the switches of `src/codex.rs` against a model on loopback that asks for patches, and exits 1
where one goes through, or where none does with the hook off, since it then shows nothing. Where the hook's hash is another
one, `hooks/list` of `codex app-server` names it. Then the files above are recorded again.
