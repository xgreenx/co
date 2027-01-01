- **A decision that was recorded from a copy finds the owner's message behind it:** a manager runs `co decision tie --dry-run`, which
  counts, then `co decision tie --to <new folder>`. It looks in the manager's own conversations for the one message within five
  minutes of the decision, or of its day where no time is known, that holds its words; words of fewer than 16 characters have to be
  all of it. The decisions log gets the link and how many characters the copy lacks, and none of the text. `co decision show`, a take
  and a review then say "found by day and words", and the link opens the copied line.
- **Messages that say more than their copy are kept once a manager has read them:** the folder holds them in parts of some 10,000
  tokens, which its owner's account alone may open. Write `none`, `<task>=<words>` or `wrong message` into an answer and run
  `co decision tie --read <part>`. The decision keeps its id, its rows and its points, and shows the whole message from then on.
  A part may be read again: words marked later are hidden from then on, and what was marked once stays so. A message called wrong
  is not tied again. One that the log keeps already is put to the manager too, since the decision shows it at once. Earlier versions pass over the new lines of the log and warn of each.
