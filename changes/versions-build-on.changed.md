- **`co` builds its next version over what it compiled for the one before,** with the profile `work`, in one folder. The
  tests for macOS alone run only for a version that changes them or the code that they answer for, or after one at which a
  test failed. The folder is emptied for another compiler, on a short disk, and by `co run anew` of `co`'s own repository.
