- **`stored-form` compares a type that moved, or that is read as another:**
  - One that is gone from its path is compared with the one of its name elsewhere that has a field or a kind in common with
    it. Where several may stand in its place and none reads all that it wrote, the find names them.
  - With `from`, `try_from`, `into` or `transparent`, the type that is read or written there is compared.
  - A struct that becomes an enum is asked about, and so is a field that keeps its name and gets a type which does not read
    the older one, such as `u32` after `u64`.
  - An older text for it lies under the path that the type had: `tests/stored/<that path with dots>.json`.
- **Each project is read anew once,** since the index holds more.
