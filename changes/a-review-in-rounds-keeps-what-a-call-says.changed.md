- **What a call says beside the form of a review stays until the verdict:** `--checks`, `--critical`, `--met` and `--clone` of an
  earlier call go into the form, and the question of the next round names them.
- **An approve in one call after a push says what its reviewer was given:** `co verdict <link> approve --sha <head>` takes over
  whether they had the whole change; the checks are asked again.
- **A review without findings is not asked to sort them:** the last `[[round]]` of `reviews.toml` goes to a form with a finding
  alone, and the round before it records the verdict of any other.
