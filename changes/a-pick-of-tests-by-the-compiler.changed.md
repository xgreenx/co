- **`co run add` picks tests by what the compiler finds, no longer by names in the text.** Before, it left out a test whose
  code means something else by a name since the change: a method of the same name on a type that derefs to another, a
  function that a `use` with a star brings in, a test that a macro makes.
  - The list of the change is held against that of main. Where the files have none, the last commit of the change that has
    a whole one tells what it brought, and a change inside the body of a function since then picks the tests that reach the
    function.
  - Where no list tells which tests a change affects, none runs, and the first line of the answer says so and why.
    Push the commit, which gets its list then, or name the test; `--all "<why>"` runs every one.
