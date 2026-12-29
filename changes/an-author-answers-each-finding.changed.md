- **An author's own review answers each open finding of a medium or high severity.** Under `answered` in the findings file it names
  the commit that mends the finding, and a test where one shows it, or says with `stays` why it is left as it is. An approve without
  them is refused, and the refusal prints each finding with the author's last answer, ready to copy. The next reader sees the answer
  under its finding in `co pr diff`. Where nothing was left to push, the author's review at the same commit calls that reader back.
