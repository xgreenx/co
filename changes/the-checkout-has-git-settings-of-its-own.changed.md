- **Your company's checkout and its worktrees read git settings of their own,** from `build/git-hooks/company/config`, which
  you write; no clone reads them. `co hook clones` names that file, so with an App write `build/git-hooks/public.config`
  anew: `bin/co hook clones > build/git-hooks/public.config`. Until then each session says that the file differs.
