- **End the server of the compiler's cache once,** when no build runs on this machine: `SCCACHE_SERVER_PORT=<port> sccache
  --stop-server`, with the port that `[copies]` of `lanes.toml` names. It keeps the lower priority of the run that started
  it, and the next run starts a new one. On macOS `ps -o pri= -p $(lsof -nP -ti tcp:<port> -sTCP:LISTEN)` then prints 31,
  not 20.
