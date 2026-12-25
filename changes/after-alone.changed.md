- **What a row waits for stands in the column `after` alone.** `co` reads no order any more from the column on the rows
  beside, from `waits for` or `starts after`, from an owner cell or from a sentence. `co plan` names the open rows it
  writes in a table without that column, since each may start now. `co plans-after`, which moved older plans, is gone.
