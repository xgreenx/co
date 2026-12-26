- **The daemon reads what git itself holds from its own copy of the repository:** the files a request changes, compares of
  two commits, a commit's parents and a request's commits. GitHub is asked where the two ends of a request stand and how
  many files it counts between them; where the copy tells another number, and where there is no copy, GitHub's own list
  is read as before.
