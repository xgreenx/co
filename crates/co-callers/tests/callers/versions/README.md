# Contracts of two versions of solc

`new.json` holds the trees that solc 0.8.33 makes of `New.sol` and what it imports, `old.json` those that 0.8.15 makes of
`Old.sol`. After a change of a contract, in this folder, with the compilers that forge installed:

```sh
python3 -I - <<'PY'
import dataclasses, json, pathlib, subprocess

@dataclasses.dataclass
class Asked:
    language: str
    sources: dict
    settings: dict

for name, version, file in [("new", "0.8.33", "New"), ("old", "0.8.15", "Old")]:
    paths = ["contracts/Fees.sol", f"contracts/{file}.sol"]
    asked = Asked(
        "Solidity",
        {path: dict(content=pathlib.Path(path).read_text()) for path in paths},
        dict(outputSelection={"*": {"": ["ast"]}}),
    )
    [home] = [
        folder
        for folder in (pathlib.Path.home() / kept for kept in [".svm", "Library/Application Support/svm"])
        if folder.is_dir()
    ]
    solc = [home / version / f"solc-{version}", "--standard-json"]
    told = subprocess.run(solc, input=json.dumps(dataclasses.asdict(asked)), capture_output=True, text=True, check=True)
    sources = json.loads(told.stdout)["sources"]
    pathlib.Path(f"{name}.json").write_text(json.dumps(dict(sources=sources), separators=(",", ":")) + "\n")
PY
```
