- **A row ends with one look.** `co plan steps` and `--steps-file` refuse a last step that takes a time, such as `live: the
  calls of an hour`, and say where the measure goes: on a copy in a step before the merge, or into a reminder by
  `co remind add … --row`. Steps that stand already stay.
- **A row of several requests is asked about.** Where its steps hold more than one `merged:`, `co plan` asks whether each is
  a row of its own. Where a new row's text says that it comes after an open row and its `after` cell does not, `co plan` with
  `asks_split` asks for the cell.
