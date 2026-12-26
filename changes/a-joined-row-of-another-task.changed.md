- **A row whose change goes into the request of another task has that on record in its own task.** `co pr join` writes it, for a
  request that is open and for one that merged. The row ends with that merge, its stage names the request, and its task stays
  open until then. The request keeps its one task, one thread and one set of reviews.
- **`co pr join` refuses a row that the owner's stop holds,** and one held row of any task keeps the whole request from
  merging.
