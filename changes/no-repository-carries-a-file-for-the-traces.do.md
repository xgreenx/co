- **Take `.github/workflows/callers.yml` out of your repositories before the update:** the workflow that it calls is gone.
  The daemon makes the index of each repository that a project in `projects.toml` names. `co settings project` lays no
  workflow, and says where a project is missing.
