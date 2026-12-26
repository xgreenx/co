- **A company may stand without a repository on GitHub:** leave `repository` out of `[company]` in company.toml. Its main
  branch and its task store are then those of the main checkout, and nothing is fetched or pushed, whatever remotes git
  knows there. With `repository`, a checkout whose `origin` is missing or names another is refused as before.
  `co update` does not work there yet: it asks for `origin/main`.
