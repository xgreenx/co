# PostgreSQL 18 from its own archive, as root: a throwaway server on localhost whose user and password are open to each job.
curl -fsSL --retry 3 -o /usr/share/keyrings/pgdg.asc https://www.postgresql.org/media/keys/ACCC4CF8.asc
echo '0144068502a1eddd2a0280ede10ef607d1ec592ce819940991203941564e8e76  /usr/share/keyrings/pgdg.asc' | sha256sum -c -
echo 'deb [signed-by=/usr/share/keyrings/pgdg.asc] https://apt.postgresql.org/pub/repos/apt noble-pgdg main' \
  > /etc/apt/sources.list.d/pgdg.list
apt-get update -q
apt-get install -yq --no-install-recommends postgresql-18
# The machine goes after its job, so nothing needs to reach the disk. TLS is off, as in the image the repositories' CI uses.
printf '%s\n' 'ssl = off' 'fsync = off' 'full_page_writes = off' 'synchronous_commit = off' 'max_connections = 200' \
  > /etc/postgresql/18/main/conf.d/build.conf
setpriv --reuid=postgres --regid=postgres --init-groups psql -qc "ALTER USER postgres PASSWORD 'build'"
