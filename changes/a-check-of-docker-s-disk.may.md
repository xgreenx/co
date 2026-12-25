- **`co` looks at what Docker keeps on its disk:** a row of `checks.toml` with
  `docker_disk = { gb = 59.8, percent = 80 }` in place of `run`. It tells once that the bar is passed, and again only
  after it was under it. `gb` is what the disk can take, in GB of 10^9 bytes, as Docker counts. Neither figure has a
  default.
