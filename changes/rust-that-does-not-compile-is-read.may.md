- **Rust that does not compile is read as text by `rust-analyzer`,** for a repository in no project of `projects.toml`, in the
  same sandbox. The index then says that many calls are missing. To have it: `rustup component add rust-analyzer` for any
  toolchain of this machine.
