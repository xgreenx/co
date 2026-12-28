- **A page goes live before the checks on its main branch have ended,** where they passed on the same files before the merge.
  A commit just merged is proven by the request that brought it once all of this holds: `ci` and a check named `browsers`
  passed at the request's head, that head held main's last commit, and the merge left its files as they were. A check that
  was skipped or still runs proves nothing, and a red job on main refuses the commit. Without a check `browsers` on its
  requests, a page waits for main as before.
- **`co page live`, the update that lays a page and the merge of a `[[gate.merge.pins]]` line take the same proof,** and the
  pull request that names the page says which of the two it stands on.
- **`co pr merge` goes on over a failed or running check that the branch's rules don't require,** once every required one
  passed. It prints them and asks for no `--read`.
- **`co page live` opens no request for commits that change no file under `page/`,** and says so. The next one that changes the
  page brings them along.
- **`co page live` finds its open request in a session without the owner's login too,** and tells when GitHub does not answer.
  It took that for a request not opened yet, and stopped at opening a second one. Where the open one was closed unmerged, the
  next call opens another.
