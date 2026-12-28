//! A `cargo test` as another machine runs it in a project that has settings for nextest: as `cargo nextest run`, which
//! starts the tests of all test programs side by side, each in a process of its own.

use std::path::Path;

use co_core::Sha;

use super::{
    Git,
    Stays,
};
use crate::picked::{
    GOES_ON,
    PickedTests,
};

/// What the machine runs in the place of the command.
const SCRIPT: &str = include_str!("nextest.sh");
/// By this file a project says that nextest runs its tests.
const SETTINGS: &str = ".config/nextest.toml";
/// The option of nextest by which a run ends at the first.
const ENDS_EARLY: &str = "--fail-fast";
/// The options of `cargo test` that nextest reads alike.
const ALIKE: &[&str] = &[
    "--workspace",
    "--all",
    "--locked",
    "--offline",
    "--all-features",
    "--no-default-features",
    "--release",
];
/// The same, each with a value.
const VALUED: &[&str] = &["-p", "--package", "--exclude", "--features", "-F"];
/// The options, read alike too, that choose which programs run, so that no test in a text does.
const PROGRAMS: &[&str] = &["--lib", "--bins", "--tests", "--all-targets"];
/// The same, each with a value.
const NAMED: &[&str] = &["--test", "--bin"];
/// What a test program takes behind the `--` and nextest there too.
const BEHIND: &[&str] = &["--exact", "--ignored", "--include-ignored"];

/// A `cargo test` whose every word nextest has too.
pub(crate) struct Nextest {
    /// The same for nextest.
    words: Vec<String>,
    /// Whether it runs the tests in the texts of the code as well, which nextest leaves out.
    texts: bool,
}

impl Nextest {
    /// `command`; none where it is no `cargo test`, or has a word that nextest reads otherwise or not at all.
    fn of(command: &[String]) -> Option<Nextest> {
        let [cargo, test, rest @ ..] = command else {
            return None;
        };
        if cargo != "cargo" || test != "test" {
            return None;
        }
        // One run tells every test that fails.
        let mut words = ["cargo", "nextest", "run", GOES_ON, "--no-tests=pass"]
            .map(str::to_owned)
            .to_vec();
        let mut texts = true;
        let mut rest = rest.iter();
        while let Some(word) = rest.next() {
            let (option, value) = match word.split_once('=') {
                Some((option, value)) => (option, Some(value)),
                None => (word.as_str(), None),
            };
            let valued = VALUED.contains(&option) || NAMED.contains(&option);
            match option {
                GOES_ON => continue,
                "--" => {
                    Nextest::behind(rest.as_slice())?;
                    words.push(word.clone());
                    words.extend(rest.cloned());
                    break;
                }
                _ if valued => {
                    let value = value.or_else(|| rest.next().map(String::as_str))?;
                    words.extend([option.to_owned(), value.to_owned()]);
                    texts = texts && !NAMED.contains(&option);
                    continue;
                }
                _ if ALIKE.contains(&option) || !option.starts_with('-') => {}
                _ if PROGRAMS.contains(&option) => texts = false,
                _ => return None,
            }
            words.push(word.clone());
        }
        Some(Nextest { words, texts })
    }

    /// Nothing where nextest has not each of `words`, which stand behind the `--`.
    fn behind(words: &[String]) -> Option<()> {
        let mut words = words.iter().map(String::as_str);
        while let Some(word) = words.next() {
            match word {
                "--skip" => _ = words.next()?,
                _ if !word.starts_with('-') || BEHIND.contains(&word) => {}
                _ => return None,
            }
        }
        Some(())
    }

    /// What the machine runs for `command`, which stands in `folder` of `commit`: `command` itself, unless nextest can take
    /// its place there or it keeps to the tests `picked`.
    pub(crate) fn instead(
        git: &Git<'_>,
        commit: &Sha,
        folder: &Path,
        command: Vec<String>,
        picked: Option<&PickedTests>,
    ) -> Result<Vec<String>, Stays> {
        let nextest = Nextest::of(&command);
        if nextest.is_none() && picked.is_none() {
            return Ok(command);
        }
        let settings = folder.join(SETTINGS);
        let settings = settings.to_string_lossy();
        let listed = git.read(&["ls-tree", "--name-only", commit.as_str(), &settings])?;
        let nextest = nextest.filter(|_| !listed.is_empty());
        if nextest.is_none() && picked.is_none() {
            return Ok(command);
        }
        let digests = picked.map(PickedTests::digests).unwrap_or_default();
        let command = match picked {
            Some(picked) => picked.kept(command),
            None => command,
        };
        let texts = nextest.as_ref().is_some_and(|nextest| nextest.texts);
        let texts = if texts { "texts" } else { "none" };
        let script = ["bash", "-c", SCRIPT, "nextest", texts].map(str::to_owned);
        let own = [digests, command.len().to_string()];
        let words = script.into_iter().chain(own).chain(command);
        let is_first = picked.is_some_and(PickedTests::ends_early);
        let nextest = nextest.into_iter().flat_map(|nextest| nextest.words);
        let nextest = nextest.map(|word| match word.as_str() {
            GOES_ON if is_first => ENDS_EARLY.to_owned(),
            _ => word,
        });
        Ok(words.chain(nextest).collect())
    }
}
