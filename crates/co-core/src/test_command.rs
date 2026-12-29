//! The commands that run a project's tests.

/// A program that runs tests, by how it is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCommand {
    /// Cargo.
    Cargo,
    /// Foundry.
    Forge,
    /// The `test` script of a package, by npm.
    Npm,
    /// The same by pnpm.
    Pnpm,
    /// The same by Yarn.
    Yarn,
    /// The same by Bun.
    Bun,
}

impl TestCommand {
    /// Each of them.
    pub const ALL: [TestCommand; 6] = [
        TestCommand::Cargo,
        TestCommand::Forge,
        TestCommand::Npm,
        TestCommand::Pnpm,
        TestCommand::Yarn,
        TestCommand::Bun,
    ];

    /// The words that each of its runs begins with.
    pub const fn words(self) -> &'static str {
        match self {
            TestCommand::Cargo => "cargo test",
            TestCommand::Forge => "forge test",
            TestCommand::Npm => "npm test",
            TestCommand::Pnpm => "pnpm test",
            TestCommand::Yarn => "yarn test",
            TestCommand::Bun => "bun run test",
        }
    }

    /// Whether `command` is a run of it.
    pub fn starts(self, command: &[String]) -> bool {
        let mut given = command.iter().map(String::as_str);
        self.words()
            .split(' ')
            .all(|word| given.next() == Some(word))
    }
}
