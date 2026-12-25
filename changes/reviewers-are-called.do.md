- **`co` can call the reviewers of a pull request by itself.** Set `reviewers_called = "<time>"` in `build/routing.toml`: each
  pull request linked from then on has every open seat of its route called once it is no draft, and again after a push
  once its checks pass. Its author's own new ask of such a seat is refused; a question about a call goes with `--re`.
