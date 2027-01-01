- **A pull request that only moves the company to another version of `co` may merge with no review:** `unreviewed_versions`
  under `[gate.merge]` of `approvals.toml` names the repositories. It holds for the very commit that the daemon made and
  tried, which changes the pin's two files alone, while the new version is ahead of the old one and every pull request
  merged between them had its reviews. It merges by itself once the checks of the version's commit passed. Where a fact
  fails, also at the merge, or the key is taken out, the reviews are asked as before. A version before this one refuses the key.
