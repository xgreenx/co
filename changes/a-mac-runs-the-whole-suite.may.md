- **The machine of the daemon can run all tests of `co`, once for each numbered version.** `whole_suite = "02:00"` in `[next]` of
  `version.toml`, beside `here = true`, names the time of the day in UTC from which it starts. A team lead hears which tests
  fail, and nothing waits for them. It takes an hour or more and 12 GB of disk.
