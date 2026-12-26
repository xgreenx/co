- **A request calls a role by what its change holds, not by its files alone.** `[[review.scope]]` in `routing.toml` names a
  `scope` of `scopes.toml`, a `repo` (`*` for each) and an `importance`. The daemon reads a request once it is linked and at
  each push, drafts too, and gives it each importance whose scope its change is in: the reviewers of that importance are
  called. `co pr state` says which lines called for it, and the author hears of it. A push renews the places, and the tag
  goes where none is left.
  `co pr tag <link> <importance> --off --reason "<why>"` takes such a tag back: a team lead does, or a member of a role it
  called, but not the author. It covers the places the tag named; a later push that is in the scope in another file, or
  with more lines, brings it again. A tag that a team lead set goes by a team lead alone, as before. Where nobody but the
  author could give the review, no tag is set and a team lead hears of it.
  `co settings check` refuses a rule whose scope or importance is not there. The version before refuses the key `scope`
  under `[review]`: write it after the update, and take it out before a way back.
