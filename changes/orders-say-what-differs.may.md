- **A recorded order says what will be done otherwise, before its work starts.** With `asks_word = true` in `build/routing.toml`, each
  new order of the owner's gets a word on it: what will be otherwise, and a place for each of its sentences. Without the line
  nothing is asked, and an order recorded before it owes no word. An older version does not read a `routing.toml` with this line: add
  it once this version serves, and take it out before you go back.
  - `co decision add` takes `--otherwise "<feature or sentence>: <what instead>; why: <why>"`, or `--otherwise nothing`, and
    `--settled`, `--no-wish`, `--not-built` and `--follows` for the sentences that no feature is asked by. The first call prints them
    numbered, and a sentence without a place refuses the record.
  - `co plan row` and `co plan write` ask the same of a row that is new, or whose `feature`, `what` or `gives` changes.
  - Each difference goes to the owner as a question of its own, once. `co decision word` gives a word later, and asks again what
    was not asked. `co decision show <id> --said` prints the word and how each difference stands.
