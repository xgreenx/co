- **Three jobs share the tests of a request,** `Tests on Linux, 1 of 3` to `3 of 3`: each builds them and runs a third. The first
  also runs the doc tests, the samples and the trial. `ci` waits for all three and the lints.
