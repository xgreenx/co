- **A row of a plan says with which row of another repository it does one thing, and what both hold to.** The new column
  `shares` holds it: `T-0002/Marks: the marks of the page`, a row of the same plan without its task, and a semicolon between
  two. One of the two rows names the other; `co order <task>` shows it at both, and so does a write of either. Refused are a
  row that no plan has, one without what is shared, and two rows that work in one repository alone. The plan's lead adds the
  column to the table with `co plan <task> plan.md`; from then on `co plan row <row> --set "shares=…"` writes a cell.
