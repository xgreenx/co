- **A check can ask how a value stands to a limit, and where Rust itself may end the program.**
  - `must arg length compared` asks whether each way to a place took a branch by that value. `less than`, `at most`, `more than` and
    `at least` ask how it stands to a limit, which is a constant, a fixed value, the answer of a function or a field. It says that
    the value was looked at, not that the limit is the right one.
  - `find crash` lists each index, slice, division and overflow that the code alone does not show to fit. `in F` says who reaches
    one, and `arg index compared` whether its value was looked at.
  - The facts have a new form, so each crate is read anew once.
