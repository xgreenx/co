- **`co settings check` names each path of `routing.toml` whose file is gone from its repository's main.** Such a file was
  renamed, split or removed, and nobody is asked to review it any more. It is told as "Nothing wrong" and refuses nothing.
  A path with a `*` is not looked at. A repository that the daemon has not copied is named as not looked at.
