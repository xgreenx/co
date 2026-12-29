- **The lints read a request from outside in time for its review:** once its head has waited for two hours, its build goes
  before yours. For twenty minutes only a merge that waits in the same repository stops it. Your requests in other
  repositories are built beside it, and each of the same one waits for one such build at most. Yours
  begins as soon as that one ends or its twenty minutes are over.
