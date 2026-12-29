- **`co callers` reads a merged request whatever git settings its reader has:** it counts the lines as GitHub does. With
  `diff.algorithm = histogram` it could refuse one that merged whole.
- **A package that names its workspace in another folder keeps one choice of versions:** where the commit has no
  `Cargo.lock`, the one that cargo wrote to the workspace's root is there for each later build.
