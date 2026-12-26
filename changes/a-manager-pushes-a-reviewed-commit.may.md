- **`co pr push`:** an owner of `[gate.push]` pushes a reviewed commit that its author cannot push, such as a change of
  a workflow, from the account gh is signed in as. It needs the author's own approve at that commit and the approves
  of others that `[gate.push]` and the paths ask for, a security auditor's for any file below `.github/`. It lands
  only as a fast-forward on a branch that is neither the default nor guarded, and pushes on a second call that names
  the digest of the change the first one printed. Below `.github/`, a line other than a blank, a comment, a plain name
  or a pin of the same action to a full commit also needs `--decision`, a decision that names the commit or the push.
