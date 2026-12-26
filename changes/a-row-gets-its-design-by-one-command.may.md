- **`co pr design T-0001/Menu --role security-auditor` opens the design of a row:** a draft request with the row's goal alone
  in it, at its row. `co` calls one free member of each role named on it, an architect and a developer always among them,
  and asks each for a design of its own. The manager alone takes a role off, with `co pr tag <link> design:<role> --off
  --reason "<why>"`.
- **Designs lie in one private repository,** the one whose path rule in `routing.toml` names `designs/**`. A request that
  changes them alone links to any task, and takes no place among the open requests of its repository.
