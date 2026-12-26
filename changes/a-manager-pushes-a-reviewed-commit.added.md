- **`co pr push`:** a manager pushes a reviewed commit that its author cannot push, such as a change of a workflow,
  from the account gh is signed in as. It needs the author's request and a security auditor's approve at that commit,
  lands only as a fast-forward on a branch that is neither the default nor guarded, and pushes on a second call that
  names the digest of the change the first one printed. A change that reaches a secret, an environment, a token that
  writes or another branch's code also needs the owner's decision.
