- **`co verdict` refuses an approve that lacks a check which the merge asks of the reviewer's role,** as `[[gate.merge.asked]]`
  of `approvals.toml` names it, and names the files. The reviewer adds the check to `--checks`, or says with
  `--critical "<why>"` why the merge stays the owner's: the task's team lead gets the sentence.
