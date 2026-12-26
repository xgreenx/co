- **`co aws session <profile>` prints a short session of an AWS account, for `credential_process` in `~/.aws/config`.** The
  daemon signs in, so the key can stay closed to every other program. `build/aws.toml` names the accounts, the role of each
  and the policies that cut it; without the file no session is handed out.
- **`[lock.vars]` in `shell.toml` names variables that a locked command starts with, each a path:** with `AWS_CONFIG_FILE`
  there, members' programs read a config of their own, and everybody else keeps `~/.aws/config`.
