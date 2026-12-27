- **The index of who calls whom has a reader for each language,** and a repository with two gets the parts of both. Where one
  gives none, a line says why, and the other part stays. JavaScript and TypeScript are read by `scip-typescript`: all
  scripts of a repository that has a `package.json` or a `tsconfig.json` at its top, without its packages, and nothing of
  the project is started. It is installed with
  `npm install --global --ignore-scripts @sourcegraph/scip-typescript@0.6.2`, where the daemon's `PATH` finds it and
  `node`; without it a line says so. Scripts of a request from outside the company are not read.
