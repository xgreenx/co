//! What a file of Solidity is for, by its path.

use crate::TestPath as _;

/// The path of a file in its repository.
pub trait SolidityPath {
    /// Whether it holds contracts.
    fn is_solidity(&self) -> bool;
    /// Whether its contracts are never deployed: they test others, stand in for them, or start a deployment.
    fn is_beside_deployed(&self) -> bool;
    /// Whether it holds contracts of the repository's own that are deployed, so that the lints ask about them.
    fn is_deployed(&self) -> bool;
}

impl SolidityPath for str {
    fn is_solidity(&self) -> bool {
        self.ends_with(".sol")
    }

    fn is_beside_deployed(&self) -> bool {
        let (folders, name) = self.rsplit_once('/').unwrap_or(("", self));
        let beside = |folder: &str| {
            matches!(folder, "fixtures" | "mocks" | "script" | "scripts")
                || folder.ends_with("-fixtures")
                || folder.ends_with("_fixtures")
        };
        self.is_solidity()
            && (self.is_test()
                || folders.split('/').any(beside)
                || name.split('.').skip(1).any(|part| part == "s"))
    }

    fn is_deployed(&self) -> bool {
        let of_library = |part: &str| matches!(part, "lib" | "node_modules");
        self.is_solidity()
            && !self.is_beside_deployed()
            && !self.split('/').any(of_library)
    }
}
