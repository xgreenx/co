- **Three lints read TypeScript and JavaScript,** without Node and without the project's packages, and ask about what a
  change adds: `branches-on-one-value`, three or more; `value-written-twice`, in another file or under another name; and
  `unused-code`, a file, a function or an `export` that nobody uses. Each starts as `told` in `lints.toml`. For `unused-code`
  write there which files each repository starts in, its tests and tools among them, or it is not looked for:

  ```toml
  [lint.unused-code.entries]
  "owner/repo" = ["src/main.ts", "tests/**", "*.config.ts"]
  ```
