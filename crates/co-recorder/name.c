/* Linked into each program of a counted build: names the file of its counters by the test that the program runs for. The
   test's number stands in the soft limit of message queues, which every program that it starts inherits, whatever is left of
   the environment. Without a number the counts go nowhere. */
/* As in `folder.rs`: a limit from here on is no test's number. */
#define NUMBERS 400000

#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>

/* Nothing names the library that a guard of the stack comes from as Rust links a program. */
__attribute__((constructor(101), no_stack_protector)) static void name(void) {
  struct rlimit limit;
  char file[4096] = "/dev/null";
  if (!getrlimit(RLIMIT_MSGQUEUE, &limit) && limit.rlim_cur < NUMBERS)
    /* %c: the counters lie in the file itself, so those of a killed program stay. %p, %m: one file for each process and
       each program that it turns into. */
    snprintf(file, sizeof file, "%s/%lu/%%p-%%m%%c.profraw", FOLDER, (unsigned long)limit.rlim_cur);
  setenv("LLVM_PROFILE_FILE", file, 1);
}
