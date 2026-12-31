- **`co pnpm` and `co npx`** put what `programs` of `build/lanes.toml` names into the queue, `pnpm test` always, and run every
  other command as it is typed. Link `bin/builds/pnpm` and `bin/builds/npx` to the stand-in of cargo, and a bare `pnpm test`
  waits its turn. For a Playwright that pnpm starts, name `pnpm exec playwright test` in `programs`.
  - Any other command, such as `npm test`, gets into the queue by `co run add` alone.
  - `rest_as_typed = true` in a row of `[start]` does the same for a program of your own.
- **The version before refuses a file with `rest_as_typed`:** write it once this one serves.
