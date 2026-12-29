- **A clone of a project that only this computer holds is that project:** `co change open`, `co run add` and every other
  command work in it, with the project's own rows of `lanes.toml`. Before, they found no project there, and only a
  worktree worked.
  `co` keeps the commit of each opened change in the project's own checkout, under `refs/co/changes/<commit>`.
  `git for-each-ref refs/co/changes` lists them.
- **A project in two languages is asked for the tests of both.** A row `[[gate.merge.tested]]` takes `folder`, and speaks of
  that folder alone; `run = ""` says that it has no tests. A row without `folder` stands in place of every command, as
  before, and the merge names those that it left out.
- **A project in a language whose tests `co` can't start by itself** (Python, Go, Ruby, Java, Elixir, PHP) keeps a change
  open until a row names its command. The refusal prints that row. Before, its tests were passed over in silence, as were
  those of a project below a folder of tests, which the merge names now.
- **In a company without developers the manager judges an author's answers.** Before, they waited for a role that nobody had.
