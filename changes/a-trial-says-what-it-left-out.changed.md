- **A trial of a version that left a step out does not pass:** `co update try` from a session under the lock can start no
  sandbox, so the new version reads none of the records that the one before left. It now ends with `not tried: the records`
  and says where to run it. Where no version serves yet, and on a system without sandboxes, nothing changes.
