- **An index that was being built when a new version of `co` came is kept.** The clippy that `co` carries is named by its
  source, compiler, system and way of building. Before, its bytes named it, and they differ between two builds of one source:
  the finished index was built again, and every crate of every project compiled anew.
