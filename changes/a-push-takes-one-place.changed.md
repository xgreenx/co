- **The checks of a push take one place of the other machine:** the commands of a step in `push` run there one after another,
  in one job. Each goes on where one before it failed. Each keeps a run of its own with its result, its log and its rewrites
  for `co run mend`, and a refused push names the one that failed. `co run list` says in the job of which run it is. Taking
  one of them out takes the others out too. A repository with a script under `away` gets a start for each, as before.
