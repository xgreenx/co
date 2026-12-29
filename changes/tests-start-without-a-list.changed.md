- **`co run add` starts each command that runs a project's tests** without a line in `lanes.toml`: `cargo test`,
  `forge test`, `npm test`, `pnpm test`, `yarn test` and `bun run test`. `programs` may be left out, and names what else the
  queue starts. Where `by_hand` is set, none of these is started past the queue
  unless it names it.
- **A draft that waits for its build is marked ready as soon as that ends,** in place of up to a minute later.
- **Where the image is missing that Docker's disk is looked at from,** the check `docker_disk` and `co disk --give-back` name
  the `docker pull` that fetches it.
