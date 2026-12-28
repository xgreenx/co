//! Which tests `co run add` of every test keeps to: those that the change in its folder can affect.

use co_callers::{
    Picked,
    Shelf,
};
use co_core::{
    Refusal,
    ShortSha as _,
    System,
};
use co_run::{
    Files,
    NamedTests,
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

/// What it runs of them, each kind with what its caller is told.
pub(crate) enum Choice {
    /// It is no run of every test.
    Unasked,
    /// Every one.
    All(String),
    /// These.
    Some(PickedTests, String),
    /// None.
    Nothing(String),
}

impl Choice {
    /// That of `command` over `files`; `all` is why its caller wants every test.
    pub(crate) fn of(
        command: &[String],
        files: &Files,
        all: Option<&str>,
        company: &Company<'_>,
    ) -> Result<Choice, Refusal> {
        if NamedTests::every(command).is_none() {
            return match all {
                None => Ok(Choice::Unasked),
                Some(_) => Err(Refusal::new(
                    "`--all` is for a run of every test, `cargo test --workspace`: this command says itself which it runs",
                )),
            };
        }
        if let Some(why) = all {
            return Ok(Choice::All(format!("all tests run: {why}\n")));
        }
        if command.iter().any(|word| word == "--") {
            return Ok(Choice::All(
                "all tests run: the names of some would stand behind the `--`, which this command has for itself\n".to_owned(),
            ));
        }
        Choice::made(files, company).or_else(|why| {
            tracing::debug!(%why, "co run: no tests are picked");
            Ok(Choice::All(format!("all tests run: {why}\n")))
        })
    }

    fn made(files: &Files, company: &Company<'_>) -> Result<Choice, Refusal> {
        let (Some(repo), Some(commit)) = (&files.repo, &files.commit) else {
            return Err(Refusal::new(
                "its folder is in no clone of a repository of GitHub with a commit",
            ));
        };
        let here = Here {
            clone: files.clone.clone(),
            repo: repo.clone(),
        };
        let shelf = Shelf::of(&company.state_dir()?, repo);
        let base = here.base(commit)?;
        let picked = |shelf: &Shelf| {
            shelf.picked(&here.clone, &base, &files.tree, &System::default())
        };
        let affected = match picked(&shelf)? {
            None => picked(&shelf.pointed())?,
            affected => affected,
        };
        let Some(affected) = affected else {
            let none = format!(
                "no commit of main at or before {} has a list of its tests",
                base.short_sha()
            );
            let pointed = Pointed {
                repo: here.repo.clone(),
                base: base.clone(),
                head: base,
            };
            let stands = company.point(pointed, &here.clone, false)?;
            return Err(Refusal::new(match stands {
                Some(Pointing::UnderWay) => {
                    format!("{none}, and the daemon makes one now")
                }
                Some(Pointing::Soon | Pointing::Rests) | None => none,
            }));
        };
        let (since, all) = (affected.since.short_sha(), affected.all);
        let (tests, whole) = match affected.picked {
            Picked::All(why) => return Err(Refusal::new(why)),
            Picked::Some { tests, whole } => (tests, whole),
        };
        let unread = match affected.unread.len() {
            0 => String::new(),
            many => format!(
                "no code names {many} of the changed files, and a test that puts the path of one together as it runs does not \
                 run for it: `co callers tests` names them\n"
            ),
        };
        let unknown = match affected.left_out.len() {
            0 => unread,
            many => format!(
                "not known of {many} more, which are not compiled where the index was made, and they do not run: \
                 `co callers tests` names them\n{unread}"
            ),
        };
        if tests.is_empty() {
            return Ok(Choice::Nothing(format!(
                "nothing runs: what differs from main at {since} can affect none of the {all} tests. {EVERY}\n{unknown}"
            )));
        }
        let count = tests.len();
        let names = tests.into_iter().map(|test| test.name).collect();
        let Some(picked) = PickedTests::of(names, all) else {
            return Err(Refusal::new(format!(
                "what differs from main at {since} can affect {count} of the {all}, more than a run is told of"
            )));
        };
        let first = format!(
            "{count} of {all} tests run, those that what differs from main at {since} can affect. {EVERY}"
        );
        let said = [first].into_iter().chain(whole);
        let said: String = said.map(|line| format!("{line}\n")).collect();
        Ok(Choice::Some(picked, said + &unknown))
    }
}

/// How the caller gets every test all the same.
const EVERY: &str =
    "`--all \"<why>\"` runs every one, with those in the comments of the code";
