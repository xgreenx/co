- **The task store may have a git repository of its own:** `co task repository own`, from a team lead or the manager, moves
  its commits out of the main checkout's into `.tasks/.git`, with all of its history. A branch that somebody deletes in a
  worktree then rewrites no file that holds the store's branch, and `git gc` in the checkout touches none of its commits.
  `co task repository shared` takes it back with what was written since. A move that was cut is finished by the next one, and none begins while the
  pushes of the store fail. Do
  it in a quiet minute and start the daemon anew after it. **From then on `.tasks` is the only place of what is not
  published yet:** who deletes the folder loses it.
  With a `[lock]`, name `.tasks/.git` and `.git/co-tasks`, where the move prepares it, in `kept` before the move, once your
  members' writes go through the daemon: without both the move is refused.
