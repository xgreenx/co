- **A Rust project may test that a piece of it asks once for many things,** with the crate `co-growth`: it counts queries that
  sqlx sends to Postgres, calls over HTTP or whatever the project names, at two sizes, and holds them against a line that
  says what may grow.
