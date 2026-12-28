- **`co run add --trials <folder>` tells in one run which test notices each rule of a change.** The folder holds a patch for
  each rule, `<what the rule does>.patch`, which takes it out. The other machine tests the commit as it is, then without
  each rule over the same build, and only with the tests that the patch can affect. The answer is one table with a line for
  each: the test that fell, or that none did, that it does not compile, or that no known test reaches it. What half an hour
  leaves over goes on in a next job by itself.
