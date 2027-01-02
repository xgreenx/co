- **A repository can keep checks that run on each of its changes.** A check in the language of `co check` stands in
  `build/intents/<owner>/<repository>/<name>.txt`, below `because <link of the fault>` and `said no at <commit> <file>:<line>`.
  - It names each place on a changed line that it says no to, each other place that turned to no, and each that turned from yes to
    "can't tell". The author mends the place or says in `co pr link` why it stays.
  - `build/intents/strength.toml` says what a check does: `told`, as without an entry, holds nothing. `ask` holds an approve until
    each place has its answer, and `refuse` until the place is gone.
  - All checks of a change share 20 seconds in a process of their own. One that can't run is named as one that did not look.
  - `co costs` counts for each check what was mended and what was explained. `co settings check` names one that does not read.
  - A change from outside the company is not looked at, and a text for its public thread holds the place and a question alone.
