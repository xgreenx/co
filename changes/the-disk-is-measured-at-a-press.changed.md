- **A page may send `{"send":"measure_disk"}` to `/press`:** the disk is measured anew, and the answer is
  `{"measuring":"disk"}`. `disk.look?again=true` does the same as before, for a page that asks it so.
