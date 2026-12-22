Python 3.14's answers (Unicode 16.0.0) for every code point, as `first last` hex ranges or one hex code point a line:

- `unprintable.txt`: the ranges where `str.isprintable()` is false.
- `space.txt`: the code points where `str.isspace()` is true.

Regenerate with Python 3.14:

    python3 -c "import sys; r=[]; s=None
    for c in range(0x110000):
        p = chr(c).isprintable()
        if not p and s is None: s = c
        if p and s is not None: r.append((s, c - 1)); s = None
    if s is not None: r.append((s, 0x10ffff))
    sys.stdout.write(''.join(f'{a:x} {b:x}\n' for a, b in r))" > unprintable.txt
    python3 -c "print(''.join(f'{c:x}\n' for c in range(0x110000) if chr(c).isspace()), end='')" > space.txt
