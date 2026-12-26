- **`co pr push`:** an owner of `[gate.push]` pushes a reviewed commit that its author cannot push, such as a change of
  a workflow, from the account gh is signed in as. It lands only as a fast-forward on a branch that is neither the
  default nor guarded, and pushes on a second call that names the digest of the change the first one printed. Any
  member of the task may make the first call: it prints the commits, the change and each commit's own change of a
  file below `.github/` that several touch, with hidden signs written out, and what the push still lacks. It needs
  the author's approve at that commit and the approves of others that `[gate.push]` and the paths ask for. A file
  below `.github/` needs the approve that its row of the new `[[gate.push.asked]]` asks for, such as a security
  auditor's that carries `not-critical`, at that commit and from a member who neither wrote nor pushes it; without
  it, or without a row, it needs `--decision`, a decision that names the commit or the push.
