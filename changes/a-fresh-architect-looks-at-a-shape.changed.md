- **`co shape` lets an architect with an empty memory look at a design,** on its shape in words before the code
  (`co shape ask <task> <row> --body-file -`) and on the code of a request (`--code <link>`, from a clone at its head). It
  knows its card, what the row gives in plain words, and what is decided for the row or its repository, and it gets one
  question. Its answer is a proposal and holds up nothing: `co shape taken` or `co shape not … "<why>"` says what becomes
  of it, and the next question about the row tells what was not taken.
- **`co pr diff` tells an architect to ask it first,** once for each row, on its first request that an architect reviews.
  An answer about the shape in words stands there too, where one came before the code, and on a later request of the row the
  answer about its code. The lines of an answer that hold a credential are left out of it.
- **`shape.toml`** holds the question and the form of the answer for each of the two moments, the effort, the
  time and the most an answer may cost. Without it nothing is asked.
