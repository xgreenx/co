- **The head of an open request stays in the copy of its repository also while the open requests are not known,** as after a
  start of the daemon. A fetch of the main branch let go of it, and `git show` failed in the middle of a review.
- **A review names the daemon's copy at each file that git prints,** so its reader needs no clone.
- **The opening of a review leaves the tidying of a copy to its owner.** A tidying that outlived its fetch could run beside the
  next one.
