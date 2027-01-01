# Contracts for the reader of calls

`trees.json` is the tree that solc 0.8.33 makes of them, as forge writes it. After a change of a contract, in a copy of
this folder without `src/test`:

```sh
forge build --ast --build-info --force --remappings kit/=lib/kit/src/
python3 -I - > trees.json <<'PY'
import json, pathlib
[built] = pathlib.Path("out/build-info").glob("*.json")
sources = json.loads(built.read_text())["output"]["sources"]
print(json.dumps({"sources": dict(sorted(sources.items()))}, separators=(",", ":")))
PY
```
