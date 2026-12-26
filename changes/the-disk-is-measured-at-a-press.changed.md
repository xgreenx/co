- **A page may send `{"send":"measure_disk"}` to `/press`:** the disk is measured anew, and the answer is
  `{"measuring":"disk"}`. `disk.look` takes no field: `disk.look?again=true` is refused.
