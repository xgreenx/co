- **A company with one member takes a change to its merge.** The owner approves it with `co yes C-0001 --sha <commit>`,
  or with the link of its pull request, in a terminal of their own. `co change merge` names the command once the tests and
  the lints passed. The yes stands for each review of that commit; the next one needs its own, or a second member's review.
  Before, `co` refused to open the change of an only developer. No member gives this yes, and with two members `co` refuses it.
- **`co change merge` asks for a missing review last,** after the tests, the settings and the lints.
