- **A member's program that starts under the lock by `[lock.own]` takes no connection, and still makes its own.** It may
  listen, and macOS lets nothing through to it. The commands that it starts serve and connect as before. Run `co settings lay --lock` for it.
