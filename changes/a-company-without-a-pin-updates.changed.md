- **`co update` works in a company that `co init` made.** Without a `build/co/Cargo.toml` it takes the newest numbered
  release by its SHA-256; before, it ended with an error of git's. `co update --to 0.10.0` takes that version, an older one
  too, and each move prints how to go back. GitHub's signed record is checked where `gh` is signed in.
- **After a merge git's hook runs `co update --keep`:** a company that pins its version gets the pinned one as before, and one
  without a pin keeps the version that serves and takes its new settings. `co settings lay` writes the hook and `bin/co`.
- **A company that stands already** does the first step by hand, as the README's part on the program says, and names
  `/bin/co-*` and `/bin/.co-*` in its `.gitignore`.
