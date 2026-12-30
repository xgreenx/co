- **`co server prepare <user>@<address>` sets up a build server** from an empty Ubuntu 24.04. It shows the machine's fingerprint,
  waits for your yes and brings what the new `server.toml` names: packages, Rust toolchains, tools with their checksum. It may
  run again at any time. Runs go to a new machine once it lacks nothing. `co server check` prints what a machine lacks, with the
  command that brings it.
