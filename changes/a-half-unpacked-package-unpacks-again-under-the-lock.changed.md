- **A package that cargo left half unpacked is unpacked again under the lock:** before `co cargo` starts a light
  command, it moves each package folder below the sessions' cargo sources that has no `.cargo-ok` to `registry/aside`
  in that cargo home, while it holds cargo's own lock on the package cache. A file in it whose name the lock closes, such
  as `.env`, made every unpack after the first fail. While another cargo holds that lock, nothing is moved: that one may
  be unpacking.
