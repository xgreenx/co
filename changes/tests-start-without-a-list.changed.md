- **`co run add` starts each command that runs a project's tests** without a line in `lanes.toml`: `cargo test`,
  `forge test`, `npm test`, `pnpm test`, `yarn test` and `bun run test`. `programs` may be left out, and names what else the
  queue starts. Where `by_hand` is set, none of these is started past the queue
  unless it names it.
- **`co` knows how forge, vitest, jest, pytest, unittest and `go test` tell how many tests ran,** beside cargo, nextest and
  Playwright, for a run here and on another machine alike. A row of `tests.toml` names another runner, or takes the place of
  the one of its name; with `report` alone it counts the lines as before.
- **A draft that waits for its build is marked ready as soon as that ends,** in place of up to a minute later.
- **Where the image is missing that Docker's disk is looked at from,** the check `docker_disk` and `co disk --give-back` name
  the `docker pull` that fetches it.
