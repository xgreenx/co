- **A lint asks the author at each place it finds.** `lints.toml` says for each lint what it does (`mode`): `off`; `told`,
  where `co pr link` asks and nothing waits; `ask`, where an approve waits for the author's answers and for a reviewer's
  judgement of them; `refuse`, where the request stays a draft until the place is mended. `question` words its question.
- **A mended place is gone at the next head.** Where the code stays as it is, `co pr link --answers` takes
  `{"set": "lints", "place": 1, "question": "<lint>", "cannot": "<why>"}`, and the reviewer reads it.
- **`co costs` counts for each lint,** over thirty days, the finds that were mended, those with a reason, and the open ones.
  A lint with more reasons than mends is named to the team lead once.
- Without `lints.toml`, or with `asked = false` in it, nobody is asked, and `free-function` refuses as before.
