- **`[lock.kept_vars]` of `shell.toml` sets variables for the commands of the whole lock alone.** A value is a path or a
  plain word such as `"0"`. The name `{member}` in a path stands for the member whose command starts, so each has a folder
  of their own: `STORE = "~/stores/{member}"`. `[lock.vars]` still sets the variables of every locked command.
