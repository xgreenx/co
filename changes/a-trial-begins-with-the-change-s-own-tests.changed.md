- **A trial of `co run add --trials` starts the tests that the change brought or edited ahead of the others,** where nextest runs
  them. The first one that falls ends the trial, so it is over sooner. The output tells for each trial how long its build and
  its tests took.
