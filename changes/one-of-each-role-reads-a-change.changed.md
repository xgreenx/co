- **One member of each role reads a change at a time:** `co verdict` refuses a second one while the first reads or once they
  judged the same commit, and names them. After a push another may read in their place: from then on the first one's approve
  or `changes` counts no more, and the new reader judges each finding that is still open.
