- **A run on another machine says how many tests ran by the report of the test program,** and no longer by a line that a
  test may print: nextest and Playwright write one. Forge, and cargo's own runner, are read by their text, and only while
  they run. The message of the run's end says the same number as its output.
- **Without a report the number is "not known",** where it said 0 or nothing. A commit whose browser tests do not compile
  fails there, and is not run again here.
- **A build lacks a package there when cargo says so,** which is asked after a failure. The word `offline` in a log decides
  nothing, and a manifest or a lock file that is wrong fails the run.
- **Of a guard taken out, forge's `--json` says which test noticed it.** Two contracts with a test of one name are told apart.
