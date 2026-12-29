- **The company's Mac runs every test that macOS alone runs, for each commit of `co`'s main whose checks passed:** those in a
  module `macos` too, which no other system compiles, beside those in a module `sandbox`. The nightly run of all tests is gone,
  and with it `whole_suite` in `[next]` of `version.toml`, which no version had yet.
