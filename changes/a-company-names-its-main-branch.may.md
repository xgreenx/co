- **The company's own repository may call its main branch by any name:** `main = "trunk"` under `[company]` of
  `company.toml` names it, and without the line it is `main`. `co settings lay` writes the line where origin has no
  `main`, and `co settings check` says so where origin's default branch has another name. Write the line once this version
  serves: the one before refuses settings with it.
