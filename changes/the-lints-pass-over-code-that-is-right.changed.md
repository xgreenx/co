- **`copied-block` asks nobody about a file that a program writes,** where `.gitattributes` of the default branch calls it
  `linguist-generated`. A copy of it that stands in another file is asked about. The commit where a change left the
  default branch says so, for a push and for a request alike, into whichever branch and from whomever it comes.
- **`copied-block` names a copy once,** at the first of its places that the change adds, and no longer in each file.
- **`nested-deep` and `nested-too-deep` count from the function's own block,** past four and five levels. A module or an
  `impl` around it no longer counts, so a free function is asked about one level earlier than before. Each function has one
  find, which says how many more such blocks it has.
- **`value-written-twice` passes over a number whose name a third file exports with another value,** where the two files
  export it as well. This holds for scripts, not for Solidity.
- **`no-caller` passes over a function that code left out by a `cfg` names,** such as `entrypoint!(process)` for another
  system, in the same package or in one that uses it.
