- **Say in `unreleased.toml` why each switch is off that `co settings check` names now:** it reads the switches from
  the settings themselves, so it finds ones it missed: `enforce_reviews`, `gate.merge.self`, `lock.on`, `news`,
  `named_rows_free`, `reviewers_called`, `fresh_start`, `next` and `follow` of `version.toml`, the page's `providers`, `for` and
  `rest` of `fresh.toml`, `programs_need_gb` and `silent` of `lanes.toml`, `day` of `reader.toml`, `long_run` of
  `triggers.toml`, and `closing`, `ways`, `traces`, `bonds`, `points`, `points.before` and `uses` of `questions.toml`.
  `co unreleased` prints each that has no entry. `off` in an entry is read past; take it out. A feature on trial stays
  under "On trial" until its entry goes, also while its switch is on.
