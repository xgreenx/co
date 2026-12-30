- **A team lead or the manager keeps a branch apart before it has a request:** `co pr apart <branch> --repo <owner/name>
  --because "<why>"` now takes a branch that waits in no line too. It then opens its own request, a draft too, beside one that
  changes the same files, and no other change is sent into it. That ends once its request merged or closed, or the branch is
  deleted. The refusal names the command. How many drafts there may be stays as it is.
