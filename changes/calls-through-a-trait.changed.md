- **`co check` blames no function any more for what calls another one by the same trait.** A loop over values of any type with a
  trait counted as a loop around that trait's function in each type. Where nothing but such a call says so, the answer is now "can't
  tell", with the line of the call. What holds whichever of them it runs is told as before.
- **What the compiler writes of its own,** such as the program that runs a crate's tests, is no longer placed in `clippy.toml`.
