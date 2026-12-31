- **A chat that wrote a summary in a lent conversation gets its own one back as that turn ends,** also where another chat had
  started it. That one kept the lent conversation until its cache ended, and its messages waited for up to `summed_before`. A
  daemon started with `RUST_LOG=info` logs what keeps a chat that has a lent one for longer than two minutes.
