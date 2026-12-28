# The contracts of these tests

`trees.json` is what solc 0.8.33 prints for `Vault.sol` and the library it imports, `deep.json` for `Deep.sol`. After a
change of one:

```sh
solc --standard-json < ask.json > trees.json
solc --standard-json < ask-deep.json > deep.json
```

It runs in this folder. `solc` is forge's own copy: `solc-0.8.33` below `~/.svm` or, on a Mac, `~/Library/Application Support/svm`.
