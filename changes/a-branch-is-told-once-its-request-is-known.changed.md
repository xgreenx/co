- **An edit in a clone whose branch has no open request yet is looked at again at the next edit,** so the line on a branch of
  another piece comes once its request is open and linked. Before, the first edit there ended the look for the whole conversation.
- **`co pr link --decision` on a linked request writes the decision only once its rows are found and their chat is asked for.** A
  link that is refused there records nothing.
