- **`co callers tests` prints the tests that a change can affect,** how many of how many first. It needs no index of the change: the
  index of the nearest commit of main that has one tells what each test can run, and git tells what differs. A program that a
  test starts counts, and so does an implementation of a trait where the test calls the trait and reaches the type. A new test
  is among them by its name. A file that no code reads affects none; `Cargo.toml`, `.cargo` and what else builds everything
  affects all. Where the index cannot tell, it names all tests of the package and of those that use it, and says why.
