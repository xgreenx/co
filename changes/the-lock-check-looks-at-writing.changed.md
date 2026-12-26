- **`co lock check` looks at the places closed to writing, too:** how many of their files have a name outside them, and how
  many programs that launchd's jobs start or look for lie where a locked command writes. It follows each link, `#!` line and
  search folder to the end. `harmless` of the table takes such a path off the count.
- **It prints counts and never a path.** `co lock check --paths` names them.
