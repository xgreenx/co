- **Say in `unreleased.toml` why each switch is off that `co settings check` names now:** it reads the switches from the
  settings themselves, so it finds ones it missed: `enforce_reviews`, `gate.merge.self`, `lock.on`, `news`,
  `named_rows_free`, `reviewers_called`, `next` and `follow` of `version.toml`, and the page's `providers`. `co unreleased`
  prints each that has no entry. `off` in an entry is read past; take it out. A feature on trial stays under "On trial"
  until its entry goes, also while its switch is on.
