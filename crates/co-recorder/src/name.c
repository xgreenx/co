/* Linked into each program of a counted build: names the file of its counters by the test that the program runs for. The
   test's number, counted down from the hard limit, stands in the soft limit of message queues, which every program that it
   starts inherits, whatever is left of the environment. A program at the limit itself runs for no test, and its counts go
   nowhere. */
/* As in `folder.rs`. */
#define NUMBERS 400000

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

/* Nothing names the library that a guard of the stack comes from as Rust links a program. */
#define PLAIN __attribute__((no_stack_protector))

/* Tells the test's starter that the counts of this program are lost, by a socket whose name is no file: it reaches out of a
   sandbox that shows other files. */
PLAIN static void lost(const char *folder) {
  struct sockaddr_un to = {.sun_family = AF_UNIX};
  size_t from = strlen(folder), most = sizeof to.sun_path - 1;
  size_t skip = from > most ? from - most : 0;
  memcpy(to.sun_path + 1, folder + skip, from - skip);
  int out = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
  if (out < 0) return;
  sendto(out, "", 1, 0, (struct sockaddr *)&to, offsetof(struct sockaddr_un, sun_path) + 1 + from - skip);
  close(out);
}

PLAIN __attribute__((constructor(101))) static void name(void) {
  struct rlimit limit;
  char folder[2048], file[4096] = "/dev/null";
  if (!getrlimit(RLIMIT_MSGQUEUE, &limit) && limit.rlim_cur < limit.rlim_max && limit.rlim_max - limit.rlim_cur <= NUMBERS) {
    snprintf(folder, sizeof folder, "%s/%lu", FOLDER, (unsigned long)(limit.rlim_max - limit.rlim_cur));
    /* %c: the counters lie in the file itself, so those of a killed program stay. %p, %m: one file for each process and
       each program that it turns into. */
    if (access(folder, W_OK | X_OK)) lost(folder);
    else snprintf(file, sizeof file, "%s/%%p-%%m%%c.profraw", folder);
  }
  setenv("LLVM_PROFILE_FILE", file, 1);
}
