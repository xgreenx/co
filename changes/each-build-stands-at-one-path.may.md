- **The first build of an open request compiles what it changes alone.** Its folder begins as a copy of main's, and each
  folder of a repository now stands at one path while it builds, so cargo takes the packages of main's build as they are.
  Two builds of one repository follow each other. A folder that can't be removed keeps no other from going.
