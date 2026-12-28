- **A request names the owner's decision by which it is to merge:** `co pr link <task> <link> --decision P-…`. The watcher
  then calls an architect and a security auditor by itself, who say with `--checks covers:P-…` that the decision covers the
  change, or with `--checks not-covered:P-…` that it does not. An approve with neither leaves the seat open. `co pr diff`
  and `co verdict` print them the decision and the checks, and `co pr state` says who has yet to answer at the head.
- **Nobody is called** where the decision links the request itself, holds no more, or the merge is the company's. Where a
  reviewer's check may still give the merge to the company, the two are called once that reviewer approved without it.
- **The author hears it with their own approve** where a merge is the owner's and the request names no decision.
- **A no to the decision reaches the author,** and "every review is in", the daily notice of approved requests and the page of
  stages wait for the two answers too.
