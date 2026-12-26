- **A member needs no Claude Code:** `co start <role> --name <name> -- <program>` runs any program in the terminal as a
  member. The daemon knows it by its process, never by a variable or a flag. The name can be started again once the program
  ended.
  - **Refused:** a start from inside a member's session or from a macOS sandbox, a name that somebody else has, and a role
    that `[lock]` of `shell.toml` leaves out.
  - **Without `[lock]`,** nothing tells a program that left its session behind from one that you started.
