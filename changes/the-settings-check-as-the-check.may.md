- **`settings_check = true` in `[gate.merge.self]` of `approvals.toml`** lets the company's own repository, once `repos`
  names it, merge complete lines by itself without a job on GitHub. Where GitHub requires no check there, the settings
  check of the merge stands for it, made on the newest `main` just before. A fault keeps the request, and so does a check
  that can't run. For any other repository the key changes nothing: its files are not checked.
