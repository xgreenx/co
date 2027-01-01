- **After a restart of the daemon the page is there sooner.** Four threads check and parse the message log beside each other,
  and one folds it in the order logged as before; each line's chain is still checked. While the log is opened, the first ask
  of `page.stream` already has git tell when the plans' lines were written.
