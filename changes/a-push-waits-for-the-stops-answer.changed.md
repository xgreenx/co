- **Where `co git` can't ask whether a stop holds a push, it refuses the push of a member whose own work in that repository
  is held,** and says what to do. Such a push went with a warning. Every other push goes with it as before, and so does one
  whose answer only takes too long.
- **`co git` asks GitHub about a push only where the stop holds something that the push can be for.**
