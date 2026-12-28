- **`co run add` picks tests by what the compiler finds, no longer by names in the text.** Before, it left out a test whose
  code means something else by a name since the change: a method of the same name on a type that derefs to another, a
  function that a `use` with a star brings in, a test that a macro makes.
  - Where the commit in the folder is read already, its own list is held against that of main.
  - Before that, and in a trial, every test runs of the crates that differ and of those that use them. A change inside the
    body of one function still picks the tests that reach the function.
