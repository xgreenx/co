- **A role's prompt can carry files that other roles do not get.** `carries = ["build/templates/shared/design.md"]` at a role in
  `roles.toml` puts each of them, whole, behind the role's own text or its brief. `co roles gen` writes them in.
