- **What the owner decided before settles a difference from a newer order, once a second person confirms it.** With
  `asks_word = true` in `build/routing.toml`, whoever gives the word on an order names the older decision and quotes the words.
  - `--otherwise "2: <what comes instead>; why: <why>; by P-0001=<the owner's words there>; fits: <why>"` does it for a difference,
    `--settled "3=P-0001: <words>; fits: <why>"` for a sentence.
  - It is refused where the older decision is over, was a go for one act, is not older, or doesn't cover the repositories of the row and of
    its pull requests, and where the owner didn't say the words there or nothing but whoever recorded them shows that.
  - The lead confirms what a manager said, a manager what a lead said. `co decision show P-0002 --said` prints both texts in whole,
    how sure it is that the owner typed them, and the words nearest to the subject since then. `co decision confirm P-0002/d1` lets
    the work go on; with `--doubt "<why>"` the owner is asked.
  - A sentence that an older decision did not settle gets another place by `co decision word`, unless the owner has the question.
    The same older decision is not taken for it again after a no or a doubt, and the second person sees what the owner said no to from the same words.
  - It takes no answer back: what the owner said no to, or has as a question, is not proposed again with an older decision behind it.
  - The owner is asked too where nobody is left to confirm. Where the last one goes later, `co next` tells a manager.
    The work rests again once the older decision is replaced.
