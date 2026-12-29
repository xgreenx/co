- **A push whose base has no index has it read first,** so the compiler's lints say what the push adds. After a new version they
  compared with nothing for as long as one push followed another.
- **The bases of open requests are read in the turn of the next push too,** and a main branch that this version has not read
  goes before the heads of requests that are only built again.
- **A merge that waits for its build alone no longer stands behind pushes:** its head is built before the next one
  whose base is read already.
