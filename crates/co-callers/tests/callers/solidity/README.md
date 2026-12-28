# Contracts for the lints of quality

`src/<Lint>.sol` holds contracts that a lint names beside their twins that are right as they stand; `Near.sol` holds pairs
of bodies that look alike and do something else. `Takes.sol` imports what it does not use, and `Names.sol` imports for
others. `wide.txt` is what the test hands the compiler as `src/Wide.sol`: its calls pass on 2 ** 24 values, and a lint
that reads this repository's `.sol` files would follow them all. `trees.json` is the tree that solc 0.8.33 prints of them.
After a change of a contract, in this folder:

```sh
python3 -I - <<'PY'
import json, pathlib, subprocess
sources = {str(path): {"content": path.read_text()} for path in pathlib.Path("src").glob("*.sol")}
sources["src/Wide.sol"] = {"content": pathlib.Path("wide.txt").read_text()}
asked = {"language": "Solidity", "sources": sources, "settings": {"outputSelection": {"*": {"": ["ast"]}}}}
said = subprocess.run(["solc", "--standard-json"], input=json.dumps(asked), capture_output=True, text=True, check=True)
trees = {"sources": dict(sorted(json.loads(said.stdout)["sources"].items()))}
pathlib.Path("trees.json").write_text(json.dumps(trees, separators=(",", ":")) + "\n")
PY
```
