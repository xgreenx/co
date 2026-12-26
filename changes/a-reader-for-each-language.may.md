- **The index of who calls whom has a reader for each language,** and a repository with two gets the parts of both. Rust is
  compiled, also without a `Cargo.lock`, and a crate that does not compile leaves the others: one line names it with its
  first error. JavaScript and TypeScript are read by `scip-typescript`, all scripts of a repository that has a
  `package.json` or a `tsconfig.json` at its top; it starts nothing of the project and needs none of its packages.
  To have them: `npm install --global --ignore-scripts @sourcegraph/scip-typescript@0.6.2`, where the daemon's `PATH`
  finds it and `node`. Without it one line says that it is not installed.
