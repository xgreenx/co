# Contracts for the lints of quality

`src/<Lint>.sol` holds contracts that a lint names beside their twins that are right as they stand; `Near.sol` holds pairs
of bodies that look alike and do something else. `Takes.sol` imports what it does not use, and `Names.sol` imports for
others. `wide.txt` is what the test hands the compiler as `src/Wide.sol`, whose calls pass on 2 ** 24 values, and
`nested.txt` as `src/Nested.sol`, whose calls stand 40 deep in each other: a lint that reads this repository's `.sol`
files would follow them all. `trees.json` is the tree that solc 0.8.33 prints of them.
After a change of a contract, in this folder:

```sh
python3 -I - <<'PY'
import json, pathlib, subprocess
sources = {str(path): {"content": path.read_text()} for path in pathlib.Path("src").glob("*.sol")}
for name in ["Nested", "Wide"]:
    sources[f"src/{name}.sol"] = {"content": pathlib.Path(f"{name.lower()}.txt").read_text()}
asked = {"language": "Solidity", "sources": sources, "settings": {"outputSelection": {"*": {"": ["ast"]}}}}
said = subprocess.run(["solc", "--standard-json"], input=json.dumps(asked), capture_output=True, text=True, check=True)
trees = {"sources": dict(sorted(json.loads(said.stdout)["sources"].items()))}
pathlib.Path("trees.json").write_text(json.dumps(trees, separators=(",", ":")) + "\n")
PY
```
