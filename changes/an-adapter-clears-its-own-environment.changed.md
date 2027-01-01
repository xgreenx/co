- **A vendor CLI that serves on this machine now has its own variables cleared from a member's commands, and the launcher halts the member if that CLI's service answers a call that carries no token.** Both come from a new settings table `[launcher.adapter.<vendor>.service]`:
  - `clear`: the shell line written into the CLI's home that clears the CLI's own variables from each command.
  - `ports`: how many ports the service opens.
  - `ask`: the path a port is asked, without a token; only a `401` refusal passes.
  - `body`: the body of that request (optional).
  - `headers`: extra headers the request carries, by name (optional).

  A serving CLI whose table leaves the `service` out does not start. An adapter with no such table is unchanged.
