- **The lints read a request from outside in time for its review:** once its head has waited for two hours, its build goes
  before yours and is not stopped by them for twenty minutes, but for a merge that waits in the same repository. Your requests in other
  repositories are built beside it, and each of the same one waits for one such build at most.
