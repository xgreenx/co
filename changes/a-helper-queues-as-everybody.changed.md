- **A member whose program has a `HOME` of its own adds its runs to the one queue of the machine, by its rules.** `co run`,
  `co cargo` and `co forge` looked for the queue, the toolchains and the work folders below that `HOME`, and refused each run of
  cargo with "the Rust toolchain is not on this machine". They go by the home that the user database records, and so does the
  format of a commit. A run from the work folder of a member in another vendor's program goes to the other machine alone,
  whatever `HOME` says.
