- **`co callers` finds the entry points of any Rust program without a file:** what axum, actix-web and jsonrpsee are
  given to answer, the handlers that utoipa describes, the servers of tonic, spawned tasks and threads, handlers of
  messages and events, functions open to other languages by `extern` or wasm-bindgen, and the public functions of a
  library that no program of the repository uses. `callers.toml` tells what a repository has beyond them, as before.
