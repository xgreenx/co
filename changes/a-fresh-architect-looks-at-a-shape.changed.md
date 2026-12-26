- **`co shape` lets a fresh architect look at the design of a new feature,** once on its shape in words before the code
  (`co shape ask <task> <row> --body-file -`) and once on the code of its first request (`--code <link>`, from a clone at
  its head). It knows its card, what the row gives in plain words, and what is decided for the row or its repository, and it
  gets one question. Its answer is a proposal and holds up nothing: `co shape taken` or `co shape not … "<why>"` says what
  becomes of it, and the next question about the row tells what was not taken.
- **`co take` and `co pr link` name the command** for a row of so many points as `shape.toml` says. The file holds the
  question and the form of the answer for each of the two moments, the effort, the time and the most an answer may cost.
  Without it nothing is asked.
- **`co shape count` tells what came of it** in the last 30 days, the two moments apart: the proposals taken and not, the
  questions without an answer in time, what each took, the new features nobody asked about, and those that got another
  request after the answer.
