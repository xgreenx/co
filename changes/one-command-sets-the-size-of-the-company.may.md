- **`co staff size <name>` makes the company one of the sizes that you write in `build/sizes.toml`,** each with a number of
  members for every role. The members beyond it rest, and a larger size brings them back. Whoever sets the size stays, then who
  has a row in work, then who has an open request or an answer to give, then who was hired first. `--keep <member>` keeps one
  before all others, and `--dry-run` only says who would rest. `co staff size` alone lists the sizes. Whom you put to rest
  yourself with `co staff rest` stays at rest at each size, until you end that rest or name them with `--keep`. Somebody you hire
  later works until the next `co staff size`.
