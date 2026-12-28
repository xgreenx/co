- **A member needs no Claude Code:** `co start <role> -- <program>` runs any program in the terminal as a member, such as
  `reviewer-1`, or by the name that `--name` gives. The daemon knows it by its process, never by a variable or a flag. The
  name can be started again once the program ended.
  - **Refused:** a start from inside a member's session or from a macOS sandbox, a name that somebody else has, and a role
    that `[lock]` of `shell.toml` leaves out.
  - **With a `[lock]`,** name `started`, in the daemon's state `~/.local/state/co/<id>`, in `kept` and lay the lock
    before you take this version: it holds who each program is.
  - **Without `[lock]`,** nothing tells a program that left its session behind from one that you started.
