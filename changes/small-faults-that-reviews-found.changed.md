- **`co plan` judges an edit that was made past it.** Where `plan.md` reads otherwise than `co plan` last wrote it, each check of the
  next write compares with that earlier text: a row typed done by hand is refused, a row opened again by hand stands in the log, and each
  owner of a new row gets its brief. The command prints what changed since, and names the rows that it took over.
- **A request that waits for the owner's answer about a point calls nobody.** `co pr state` says so. Its author is asked again once the
  owner said no, or the question was taken back.
- **A lead reads how many answers of an author wait for a role's judgement,** where that role approved already and nobody was called.
  Before, the ask said that the request lacks its review.
- **A finding that its author heard of off the request, and that its reviewer then withdraws, reaches the team lead,** by its role, number and
  place.
- **The name of a file inside an e-mail that an earlier message in Slack forwarded stands beside the e-mail,** no longer among the files of
  whoever forwarded it. The manager reads it only where `manager_reads` in `slack.toml` is `everybody`.
