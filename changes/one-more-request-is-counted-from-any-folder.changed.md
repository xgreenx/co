- **The limit on open requests holds for `gh pr reopen`, and for `gh pr create -R` from a folder that is no clone.** Both went
  past it. A `gh api` call that opens a closed request again is refused, as one that opens a new one is, and names the command.
