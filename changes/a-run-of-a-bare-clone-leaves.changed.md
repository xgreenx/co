- **A run in a clone that never stood on a commit leaves for the other machine.** `co` read the log of `HEAD` there, which git
  refuses, and the run ended with "git does not read the commit". So the daemon's recordings of what each test runs never began.
