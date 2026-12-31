- **A review begins with its code ready to read:** its first lines hold a command that prints any file at the commit from a copy of
  the repository, so no reader looks for a clone. The daemon fetches the commit into that copy before it prints the review, also
  right after a push. The command works in zsh, which took the letter behind `$H:` for an order on the variable.
