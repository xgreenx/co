# The contracts of these tests

`trees.json` is what solc 0.8.33 prints for `Holes.sol`. After a change of it:

```sh
solc --standard-json < ask.json > trees.json
```

It runs in this folder. `solc` is forge's own copy: `solc-0.8.33` below `~/.svm` or, on a Mac, `~/Library/Application Support/svm`.
