- **A folder in which a member worked goes by itself once its work is done:** write `[finished]` into `disk.toml`. A clone or
  a work tree below a folder of `clones` goes `rests` after its last change once its pull request is merged or closed, and
  `trial` after it where it has none. `rebuilt` names the folders that programs write again, such as `target`: anything else
  that git ignores counts as unsaved. With `only_names = true` nothing goes and nobody is asked, and `co disk --finished`
  prints what would go: begin with that.

  ```toml
  [finished]
  only_names = true
  rests = "1h"
  trial = "72h"
  rebuilt = ["target", "node_modules"]
  ```

  What GitHub does not hold stays: a commit, a stash, a file in no commit. So does a folder without a repository, one
  that an open row names by its path or as `<owner>/<name>`, whose row is open, that a run of the queue reads, or that a
  program uses. The owner of unsaved ones is asked once, of the biggest first: an empty file `.co-done` in it lets it go,
  a line in its file `.co-keep` says why it stays.

  A clone also stays while a work tree stands on it, or while another repository below a folder of `clones` borrows its
  objects, at any depth. So does a folder with such a clone deeper in it, whatever its owner says. One that borrows from
  outside those folders is not found: mark such a lender with `.co-keep`.

  Without `[finished]`, `co settings check` asks an entry in `unreleased.toml` for `finished` of `disk.toml`.
