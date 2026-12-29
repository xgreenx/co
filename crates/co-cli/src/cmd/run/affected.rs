//! Which tests `co run add` of every test, or of whole test files or crates, keeps to: those that the change in its folder can affect.

use std::collections::BTreeSet;

use co_callers::{
    Files as Texts,
    NoList,
    Picked,
    Shelf,
    Since,
    Test,
};
use co_core::{
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    System,
};
use co_run::{
    Files,
    NamedTests,
    OwnStarts,
    PickedTests,
};
use co_watch::pointed::{
    Pointed,
    Pointing,
};

use crate::{
    Company,
    cmd::callers::Here,
};

/// What a run is asked to keep to.
pub(crate) struct Asks<'a> {
    pub(crate) command: &'a [String],
    /// Why its caller wants every test.
    pub(crate) all: Option<&'a str>,
    /// Whether the folder is a trial of the commit that it stands on, which some test has to notice.
    pub(crate) trial: bool,
    /// Whether it is over a commit of a clone that somebody else may have written.
    pub(crate) of_commit: bool,
    /// What tells the tests of a trial, where it was read for others too.
    pub(crate) since: Option<&'a Since>,
}

/// What it runs of them, each kind with what its caller is told.
pub(crate) enum Choice {
    /// It says itself which tests it runs.
    Unasked,
    /// Every one that it names.
    All(String),
    /// These.
    Some {
        picked: PickedTests,
        /// Those of which it is not known whether they can notice the change, since each starts its own program.
        untold: BTreeSet<String>,
        said: String,
    },
    /// None, since none can notice the change.
    Nothing(String),
    /// None, since only the list of its files would tell which, and there is no whole one.
    Unlisted(NoList),
}

impl Choice {
    /// That of what `asks` over `files`.
    pub(crate) fn of(
        asks: &Asks<'_>,
        files: &Files,
        company: &Company<'_>,
    ) -> Result<Choice, Refusal> {
        let command = asks.command;
        let Some(named) = NamedTests::by_files(command) else {
            return match (asks.all, asks.trial) {
                (None, false) => Ok(Choice::Unasked),
                (Some(_), _) => Err(Refusal::new(
                    "`--all` is for a run of every test, `cargo test --workspace`, or of whole test files and crates, `--test <file>` and `-p <crate>`: this command says \
                     itself which it runs",
                )),
                (None, true) => Err(Choice::picks_itself()),
            };
        };
        if let Some(why) = asks.all {
            return Ok(Choice::All(format!("all tests run: {why}\n")));
        }
        // Without what the clone lacks a list would leave out tests, and git would fetch it by the clone's settings.
        if asks.of_commit {
            return Ok(Choice::All(
                "all tests run: which of them a commit that you read can affect is not looked up\n"
                    .to_owned(),
            ));
        }
        if asks.trial && files.is_committed()? {
            return Err(Refusal::new(
                "nothing runs: the folder is as its commit has it. Commit the change first, then take the line out",
            ));
        }
        Choice::made(asks, &named, files, company).or_else(|why| {
            if asks.trial {
                return Err(Refusal::new(format!(
                    "nothing runs, since which tests the trial can affect is not known: {why}. Name the one that has to notice \
                     it: `co run add -- cargo test --workspace --test <file> <name>`"
                )));
            }
            tracing::debug!(%why, "co run: no tests are picked");
            let is_every = named.whole_crates() && named.packages.is_empty();
            let of = if is_every { "" } else { " that it names" };
            Ok(Choice::All(format!("all tests{of} run: {why}\n")))
        })
    }

    /// Why a command that names its tests is no trial.
    pub(crate) fn picks_itself() -> Refusal {
        Refusal::new(
            "`--trial` and `--trials` pick the tests themselves: they go before `-- cargo test --workspace`, with \
             `--test <file>` for those of one file. A test that you name runs without them",
        )
    }

    /// The repository and the commit of `files`.
    fn place(files: &Files) -> Result<(&Repo, &Sha), Refusal> {
        files
            .repo
            .as_ref()
            .zip(files.commit.as_ref())
            .ok_or_else(|| {
                Refusal::new(
                    "its folder is in no clone of a repository of GitHub with a commit",
                )
            })
    }

    /// The lists of the repository of `files`, and the commit of main where theirs left it.
    fn lists(files: &Files, company: &Company<'_>) -> Result<(Shelf, Sha), Refusal> {
        let (repo, commit) = Choice::place(files)?;
        let here = Here {
            clone: files.clone.clone(),
            repo: repo.clone(),
        };
        Ok((Shelf::of(&company.state_dir()?, repo), here.base(commit)?))
    }

    /// That no list tells the tests of `files`, once the daemon is asked for that of `base`.
    fn no_list(files: &Files, company: &Company<'_>, base: &Sha) -> Refusal {
        let none = format!(
            "no commit of main at or before {} has a list of its tests",
            base.short_sha()
        );
        let stands = Choice::place(files).and_then(|(repo, _)| {
            let pointed = Pointed {
                repo: repo.clone(),
                base: base.clone(),
                head: base.clone(),
            };
            company.point(pointed, &files.clone, false)
        });
        match stands {
            Err(why) => why,
            Ok(Some(Pointing::UnderWay)) => {
                Refusal::new(format!("{none}, and the daemon makes one now"))
            }
            Ok(Some(Pointing::Behind(before))) => {
                Refusal::new(format!("{none}, and the daemon makes one {before}"))
            }
            Ok(Some(Pointing::Soon | Pointing::Rests) | None) => Refusal::new(none),
        }
    }

    /// The names of the tests that the commit of `files` has, and that it lacked or held otherwise where it left main.
    pub(crate) fn tests_since_main(
        files: &Files,
        company: &Company<'_>,
    ) -> Result<BTreeSet<String>, Refusal> {
        let (_, commit) = Choice::place(files)?;
        let (_, base) = Choice::lists(files, company)?;
        let texts = Texts {
            clone: &files.clone,
            commit,
            runner: &System::default(),
        };
        texts.tests_since(&base).map_err(Refusal::of)
    }

    /// What tells the tests of each trial of the commit of `files`.
    pub(crate) fn since(files: &Files, company: &Company<'_>) -> Result<Since, Refusal> {
        let (_, commit) = Choice::place(files)?;
        let (shelf, base) = Choice::lists(files, company)?;
        let since = |shelf: &Shelf| {
            shelf.since(&files.clone, (&base, commit), &System::default())
        };
        let told = match since(&shelf)? {
            None => since(&shelf.pointed())?,
            told => told,
        };
        told.ok_or_else(|| Choice::no_list(files, company, &base))
    }

    /// Those of `named` that what differs in `files` can affect; the reason where no list tells them.
    pub(crate) fn made(
        asks: &Asks<'_>,
        named: &NamedTests,
        files: &Files,
        company: &Company<'_>,
    ) -> Result<Choice, Refusal> {
        if asks.command.iter().any(|word| word == "--") {
            return Err(Refusal::new(
                "the names of some would stand behind the `--`, which this command has for itself",
            ));
        }
        let (_, commit) = Choice::place(files)?;
        let system = System::default();
        let mut affected = match (asks.since, asks.trial) {
            (Some(since), _) => since.picked(&files.tree, &system)?,
            (None, true) => {
                Choice::since(files, company)?.picked(&files.tree, &system)?
            }
            (None, false) => {
                let (shelf, base) = Choice::lists(files, company)?;
                // The commit may have a list, which a tree has not.
                let head = match files.is_committed()? {
                    true => commit,
                    false => &files.tree,
                };
                let picked = |shelf: &Shelf| {
                    shelf.picked(&files.clone, (&base, commit), head, &system)
                };
                let told = match picked(&shelf)? {
                    None => picked(&shelf.pointed())?,
                    told => told,
                };
                told.ok_or_else(|| Choice::no_list(files, company, &base))?
            }
        };
        let others = affected.keep_to(&files.folder);
        // Ahead of a file that no list has: whether the change reaches that one is not known either.
        let (mut tests, whole) = match affected.picked {
            Picked::All(why) => return Err(Refusal::new(why)),
            Picked::Unlisted(no_list) => return Ok(Choice::Unlisted(no_list)),
            Picked::Some { tests, whole } => (tests, whole),
        };
        let all = affected.known.len();
        let programs = affected.known.iter().map(|test| test.program.as_str());
        if let Some(lacking) = named.lacking(programs) {
            return Err(Refusal::new(format!(
                "the list has no test in `{lacking}`: it has none at this commit, or did not compile where the list was made"
            )));
        }
        let since = match asks.trial {
            true => format!("the commit {}", commit.short_sha()),
            false => format!("main at {}", affected.since.short_sha()),
        };
        let reached = tests.len();
        tests.retain(|test| named.picks(&test.program, &test.name));
        let beyond: Vec<&(String, String)> = affected
            .left_out
            .iter()
            .filter(|(_, test)| {
                let picks = |test: &Test| named.picks(&test.program, &test.name);
                test.as_ref().is_none_or(picks)
            })
            .map(|(place, _)| place)
            .collect();
        if asks.trial
            && tests.is_empty()
            && !(beyond.is_empty() && affected.unread.is_empty())
        {
            let beyond = beyond
                .iter()
                .map(|(file, name)| format!("the test {name} in {file}"));
            let unread = affected.unread.iter();
            let unread = unread
                .map(|file| format!("a test that reads {file}, which no code names"));
            let all: Vec<String> = beyond.chain(unread).collect();
            let more = match all.len().saturating_sub(SHOWN) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let shown = all[..all.len().min(SHOWN)].join(", ");
            return Err(Refusal::new(format!(
                "no known test reaches what differs from the commit {}, and not known is {shown}{more}",
                commit.short_sha()
            )));
        }
        let untold = affected.untold.into_iter();
        let untold = untold.filter(|test| named.picks(&test.program, &test.name));
        let untold: BTreeSet<String> = untold.map(|test| test.name).collect();
        let others: String = others
            .iter()
            .map(|(root, many)| {
                let at = match root.as_str() {
                    "" => "at the top of the clone".to_owned(),
                    root => format!("in `{root}/`"),
                };
                let (lie, them) = if *many == 1 { ("lies", "it") } else { ("lie", "them") };
                format!("{many} that it can affect {lie} in the workspace {at}: run {them} from there\n")
            })
            .collect();
        let unread = match affected.unread.len() {
            0 => String::new(),
            many => format!(
                "no code names {many} of the changed files, and a test that puts the path of one together as it runs does not \
                 run for it: `co callers tests` names them\n"
            ),
        };
        let started = match untold.is_empty() {
            true => String::new(),
            false => format!("not known, and not run: {}\n", OwnStarts(&untold)),
        };
        let unknown = match beyond.len() {
            0 => format!("{started}{unread}{others}"),
            many => format!(
                "not known of {many} more, which are not compiled where the index was made, and they do not run: \
                 `co callers tests` names them\n{started}{unread}{others}"
            ),
        };
        let of = match named.whole_crates() && named.packages.is_empty() {
            true => "the",
            false => "those that this command names of the",
        };
        let elsewhere = (
            reached - tests.len(),
            affected.left_out.len() - beyond.len(),
        );
        let none = match elsewhere {
            (0, 0) if !others.is_empty() => {
                "None that runs in this folder notices it".to_owned()
            }
            (0, 0) => {
                "No test notices it. Not looked at are those in the comments of the code"
                    .to_owned()
            }
            (can, unknown) => format!(
                "None of these notices it. Of the tests of other files {can} can, and {unknown} are not known: leave out \
                 `--test` and `-p`"
            ),
        };
        let (ends, no_more) = match asks.trial {
            true => ("The run ends at the first that fails.", none.as_str()),
            false => (EVERY, EVERY),
        };
        if tests.is_empty() {
            return Ok(Choice::Nothing(format!(
                "nothing runs: what differs from {since} can affect none of {of} {all} tests. {no_more}\n{unknown}"
            )));
        }
        let count = tests.len();
        let names = tests.into_iter().map(|test| test.name).collect();
        let Some(picked) = PickedTests::of(names, all) else {
            return Err(Refusal::new(format!(
                "what differs from {since} can affect {count} of the {all}, more than a run is told of"
            )));
        };
        let first = format!(
            "{count} of {all} tests run, those that what differs from {since} can affect. {ends}"
        );
        let said = [first].into_iter().chain(whole);
        let said: String = said.map(|line| format!("{line}\n")).collect();
        Ok(Choice::Some {
            picked,
            untold,
            said: said + &unknown,
        })
    }
}

/// How many tests that are not known a refusal names.
const SHOWN: usize = 5;
/// How the caller gets every test all the same.
const EVERY: &str =
    "`--all \"<why>\"` runs every one, with those in the comments of the code";
