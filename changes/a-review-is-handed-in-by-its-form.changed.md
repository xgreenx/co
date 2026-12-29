- **`co pr take` writes the form of the review to a file, and `co verdict <link>` hands it in.** The form holds the head, the
  earlier findings and the author's answers to judge, the questions, the traces and the other sides to answer, the checks
  that the merge asks for, and the files to come back for. Each judgement in it is empty: a form with gaps records nothing,
  and one refusal names them all. After a push the form is brought to the new head and keeps what still stands there; the
  take and the refusal name each finding whose file changed. A second `co pr take` at the same head writes the form anew with what is
  asked by then and keeps all that is filled in.
  `co verdict <task> <link> --findings <file>` works as before.
