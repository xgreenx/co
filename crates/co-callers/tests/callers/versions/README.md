# Contracts of two versions of solc

`new.json` holds the trees that solc 0.8.33 makes of `New.sol` and what it imports, `old.json` those that 0.8.15 makes of
`Old.sol`. After a change of a contract, in this folder, with `jq` and the compilers that forge installed:

```sh
trees() {
  for home in ~/.svm ~/Library/Application\ Support/svm; do
    [ -d "$home/$2" ] || continue
    jq -n --rawfile fees contracts/Fees.sol --rawfile own "contracts/$3.sol" --arg own_at "contracts/$3.sol" '{
      language: "Solidity",
      sources: {"contracts/Fees.sol": {content: $fees}, ($own_at): {content: $own}},
      settings: {outputSelection: {"*": {"": ["ast"]}}}
    }' | "$home/$2/solc-$2" --standard-json | jq -c '{sources}' > "$1.json"
  done
}
trees new 0.8.33 New
trees old 0.8.15 Old
```
