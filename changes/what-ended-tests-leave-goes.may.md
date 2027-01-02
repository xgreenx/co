- **The daemon clears what killed tests of `co` and old checkouts of cargo leave on the disk.** It does so in its round over the
  folders of finished work, every four hours, and `co disk --finished` prints what went. Both are off until `build/disk.toml` names them:
  - `tests = "/private/tmp"` under `[finished]` lets the folder of a test go once the process that made it is gone and no other uses it.
    Such a folder is known by the file `.co-test` in it, so what older versions left stays.
  - `[finished.checkouts]` lets cargo's checkouts of a repository go: `folders` names them, each a `git/checkouts/<name>` in a home of
    cargo's, `unused` how long ago one was made at least, and `pinned_in` the folders beside `clones` whose `Cargo.lock` files name
    commits. One that a lock file names or a process uses stays, and nothing goes while cargo works in that home. Cargo makes one again
    from what it fetched.
  - The file takes no `[newer]`: add the keys once this version serves.
