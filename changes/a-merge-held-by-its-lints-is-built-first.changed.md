- **A request that is complete but for its lints is built before all others,** before a draft whose author was refused too. Its merge waits for that one build, not for those of the requests in review. That holds for a
  merge line that a person merges, and for a `co pr merge` that was refused, which then tells how long the build takes.
- **`co change merge` asks the lints too:** a place that one refuses stays out of the main branch. The lints of the compiler look at pull requests alone, and the merge says so.
