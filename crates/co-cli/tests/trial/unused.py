"""Prints each item of the workspace that a SCIP index shows no use of outside its definition, tests or crate."""
import collections
import re
import sys


def varint(b, i):
    n = shift = 0
    while True:
        c = b[i]
        i += 1
        n |= (c & 127) << shift
        if c < 128:
            return n, i
        shift += 7


def fields(b):
    i = 0
    while i < len(b):
        key, i = varint(b, i)
        kind = key & 7
        if kind == 0:
            value, i = varint(b, i)
        elif kind == 2:
            size, i = varint(b, i)
            value, i = b[i : i + size], i + size
        else:
            size = 8 if kind == 1 else 4
            value, i = b[i : i + size], i + size
        yield key >> 3, value


defined, used, linked, lines = {}, collections.defaultdict(collections.Counter), set(), {}
for number, value in fields(open(sys.argv[1], "rb").read()):
    if number != 2:
        continue
    path, marks = "", []
    for n, v in fields(value):
        if n == 1:
            path = v.decode()
        elif n == 2:
            at, symbol, roles = b"", "", 0
            for m, w in fields(v):
                if m == 1:
                    at = w
                elif m == 2:
                    symbol = w.decode()
                elif m == 3:
                    roles = w
            marks.append((varint(at, 0)[0] if at else 0, symbol, roles))
        elif n == 3:
            symbol, links = "", False
            for m, w in fields(v):
                if m == 1:
                    symbol = w.decode()
                elif m == 4:
                    links = True
            if links:
                linked.add(symbol)
    lines[path] = open(path).read().splitlines()
    for line, symbol, roles in marks:
        if symbol.startswith("local"):
            continue
        if roles & 1:
            defined.setdefault(symbol, (path, line))
        elif not lines[path][line].lstrip().startswith(("pub use ", "use ")):
            used[symbol][path] += 1


def production(path):
    return "/src/" in path and not path.startswith("crates/co-fixtures/")


def crate(path):
    return path.split("/")[1]


for symbol, (path, line) in sorted(defined.items(), key=lambda one: one[1]):
    if not path.startswith("crates/") or not production(path):
        continue
    text = lines[path][line].strip()
    uses = used.get(symbol, {})
    real = [p for p in uses if production(p)]
    if real and (not re.match(r"pub ", text) or any(crate(p) != crate(path) for p in uses)):
        continue
    word = "own-crate" if real else "tests" if uses else "none"
    print(word, "trait" if symbol in linked or "impl#[" in symbol and "][" in symbol else "plain", f"{path}:{line + 1}", text[:120], symbol.split(" ")[-1][:120], sep="\t")
