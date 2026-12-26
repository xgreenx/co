- **The daemon reads GitHub over connections it keeps open**, as the App, in place of a `gh` for each read. Reads on your own
  login, writes, job logs and artifacts still go through `gh`, and every read does where `HTTPS_PROXY` is set.
- **After a used-up limit the reads wait until the time GitHub names**, an hour at most, in place of a minute.
