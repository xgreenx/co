- **On macOS every program that `co` starts waits its turn,** a server, a session or a build as well as a command. One that
  started beside another could keep a pipe of it open, and whoever read that pipe waited for both to end.
