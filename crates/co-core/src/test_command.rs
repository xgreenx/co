//! The commands that run a project's tests, and the languages of those tests.

use std::{
    fmt,
    path::Path,
};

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

/// The language of a project's tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TestLanguage {
    /// Rust.
    Rust,
    /// Solidity.
    Solidity,
    /// JavaScript or TypeScript.
    JavaScript,
    /// Python.
    Python,
    /// Go.
    Go,
    /// Ruby.
    Ruby,
    /// Java, or another language of its builders.
    Java,
    /// Elixir.
    Elixir,
    /// PHP.
    Php,
}

impl TestLanguage {
    const ALL: [TestLanguage; 9] = [
        TestLanguage::Rust,
        TestLanguage::Solidity,
        TestLanguage::JavaScript,
        TestLanguage::Python,
        TestLanguage::Go,
        TestLanguage::Ruby,
        TestLanguage::Java,
        TestLanguage::Elixir,
        TestLanguage::Php,
    ];

    /// The programs that run tests of this language alone.
    const fn programs(self) -> &'static [&'static str] {
        match self {
            TestLanguage::Rust => &["cargo"],
            TestLanguage::Solidity => &["forge"],
            TestLanguage::JavaScript => {
                &["npm", "npx", "pnpm", "yarn", "bun", "bunx", "node", "deno"]
            }
            TestLanguage::Python => &[
                "python", "python3", "pytest", "tox", "nox", "uv", "poetry", "hatch",
            ],
            TestLanguage::Go => &["go"],
            TestLanguage::Ruby => &["ruby", "bundle", "rake", "rspec"],
            TestLanguage::Java => &["java", "mvn", "mvnw", "gradle", "gradlew"],
            TestLanguage::Elixir => &["mix"],
            TestLanguage::Php => &["php", "composer", "phpunit"],
        }
    }

    /// That of the tests which `command` runs, by its program; none where the program tells no language, as `make` does.
    pub fn of(command: &str) -> Option<TestLanguage> {
        let program = Path::new(command.split_whitespace().next()?)
            .file_name()?
            .to_str()?;
        TestLanguage::ALL
            .into_iter()
            .find(|language| language.programs().contains(&program))
    }
}

impl fmt::Display for TestLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TestLanguage::Rust => "Rust",
            TestLanguage::Solidity => "Solidity",
            TestLanguage::JavaScript => "JavaScript",
            TestLanguage::Python => "Python",
            TestLanguage::Go => "Go",
            TestLanguage::Ruby => "Ruby",
            TestLanguage::Java => "Java",
            TestLanguage::Elixir => "Elixir",
            TestLanguage::Php => "PHP",
        })
    }
}
