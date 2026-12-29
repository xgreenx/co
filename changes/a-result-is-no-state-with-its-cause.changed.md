- **`flags-for-one-state` leaves out a flag that is worked out of another one and of something besides, where both can hold.** In
  `can = focus && !zoomed` both `focus` and `can` are facts of their own. A flag that denies the other one, as `open = !closed` or
  `can = !focus && !zoomed` does, is still told with it: the two can never hold together.
