//! Which scripts and which files of Solidity are tests, by their paths: no compiler of theirs says so.

/// The path of a file in its repository.
pub trait TestPath {
    /// Whether it is a test of a script or of a contract, or stands beside one. Of a file in Rust cargo tells that.
    fn is_test(&self) -> bool;
}

impl TestPath for str {
    fn is_test(&self) -> bool {
        let (folders, name) = self.rsplit_once('/').unwrap_or(("", self));
        let holds_tests =
            |folder: &str| matches!(folder, "__tests__" | "e2e" | "test" | "tests");
        let mut words = name.split('.').skip(1);
        folders.split('/').any(holds_tests)
            || words.any(|word| match word {
                "spec" | "test" => true,
                // As in `Gate.t.sol`: Foundry names them so.
                "t" => name.ends_with(".sol"),
                _ => false,
            })
    }
}
