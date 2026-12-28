- **On another machine a few named tests go before whole suites, whoever added them.** After three such short runs the next
  long one goes, so none waits without end. Short is what is short on this machine too: tests called by name in one crate or
  one test program, and the check of one crate. `co run add` says so, and `co run list` shows the order. There is nothing to
  set.
