- **A test that starts its own test program is picked for what that runs:** where a text in the code of such a test names
  another test of its program, a change of what that one runs picks both, in `co callers tests`, `co run add` and the
  trials.
- **Where no text names it, the test is named as not known:** `co callers tests` and `co run add` print these tests, and
  the table of `co run add --trials` says "not known" with their names where it said that no test fell.
