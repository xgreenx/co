- **The daemon asks git once after each push what is not published yet,** and no longer after each write. It asks again once
  the oldest commit has waited a minute, and then says how many wait, as before.
