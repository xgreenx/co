- **`co shape` lets an architect with an empty memory look at a design,** on its shape in words before the code
  (`co shape ask <task> <row> --body-file -`) and on the code of a request (`--code <link>`, from a clone at its head). It
  knows its card, what the row gives in plain words, and what is decided for the row or its repository, and it gets one
  question. Its answer is a proposal and holds up nothing: `co shape taken` or `co shape not … "<why>"` says what becomes
  of it, and the next question about the row tells what was not taken.
- **`co pr diff` tells an architect to ask it first** where the change brings a design: it stands in one of the `scopes` of
  `shape.toml`, and no answer about its row came yet. Where one came, before the code or since, the architect reads it
  there. `co take` names the command where an architect agrees the route.
- **`shape.toml`** holds the scopes, the question and the form of the answer for each of the two moments, the effort, the
  time and the most an answer may cost. Without it nothing is asked.
