# Contracts for the reader of calls

`trees.json` is what solc 0.8.33 prints of them. After a change of a contract, from this folder:

```sh
python3 -I - > ask.json <<'PY'
import json, pathlib
files = [p for p in pathlib.Path(".").rglob("*.sol") if "test" not in p.parts]
print(json.dumps({"language": "Solidity",
                  "sources": {str(p): {"content": p.read_text()} for p in sorted(files)},
                  "settings": {"remappings": ["kit/=lib/kit/src/"], "evmVersion": "cancun",
                               "outputSelection": {"*": {"": ["ast"]}}}}))
PY
solc --standard-json < ask.json > trees.json && rm ask.json
```
