//! `co change open`: a branch becomes a change of a task by its number, and its reviewers read it at its head.

use std::{
    error::Error,
    fmt,
    time::Duration,
};

use co_core::{
    ChangeId,
    ChangeName,
    CompanySession,
    Decision,
    LintsPassed,
    NamesChange as _,
    PrLinked,
    PullRequestRef,
    Sha,
    Subject,
    TEAM_LEAD,
    UnreadFiles,
    Verdict,
};
use co_fixtures::{
    assert_alike,
    github::opened,
    tasks::{
        HEAD,
        REPO,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Carries,
    Tips,
};
use co_messages::answer::Asking;
use co_review::{
    company::CompanyError,
    hands::Giver,
    holds::Untold,
    link::{
        Link,
        LinkedFrom,
    },
    opened::{
        Branch,
        Opened,
    },
    pr_row::{
        RowLine,
        RowOfPr,
    },
};
use co_store::{
    roster::Directory,
    store::{
        Hand,
        Handed,
        Store,
        StoreError,
        Way,
    },
    task::{
        Asks,
        ByThread,
        NoCarry,
        Of,
        Task,
        TaskFile,
        Tasks as _,
        Turn,
    },
};

use crate::fixture::{
    Desk,
    HOLDS_TOKEN,
    Outcome,
    Refused,
    token,
};

/// What the changes here say of themselves.
const TEXT: &str = "Brakes hold on a wet road.\n\nThe pads are wider.";

/// `name` of the company's repository from `0…` to `head`, with one file changed.
fn branch(name: &str, head: &str) -> Outcome<Branch> {
    Ok(Branch {
        repo: REPO.parse()?,
        name: name.to_owned(),
        main: "trunk".to_owned(),
        base: commit_id("b"),
        head: commit_id(head),
        files: vec!["src/brakes.rs".to_owned()],
    })
}

trait OpensChanges {
    /// The member `key` opens `branch` as a change of the desk's task.
    fn opens_change(&self, key: &str, branch: &Branch) -> Result<Opened, CompanyError>;

    /// The verdict `given` on `change` at a commit `by` a member in a role, as the store takes it with no check.
    fn judges(
        &self,
        by: (&str, &str),
        change: ChangeId,
        given: (Decision, &str),
    ) -> Outcome;

    /// Whose turn `change` is.
    fn turn_of(&self, change: ChangeId) -> Outcome<Turn>;

    /// The desk's task as it stands.
    fn now(&self) -> Outcome<Task>;
}

impl OpensChanges for Desk {
    fn opens_change(&self, key: &str, branch: &Branch) -> Result<Opened, CompanyError> {
        self.co(key).open_change(self.id(), branch, TEXT)
    }

    fn judges(
        &self,
        (key, role): (&str, &str),
        change: ChangeId,
        (decision, sha): (Decision, &str),
    ) -> Outcome {
        self.write_as(
            key,
            Verdict {
                subject: Subject::Change(change).into(),
                sha: Some(commit_id(sha)),
                ..verdict_of(role, decision)
            },
        )
    }

    fn turn_of(&self, change: ChangeId) -> Outcome<Turn> {
        let task = self.now()?;
        let turn = task
            .turns(&mut NoCarry)
            .by(&ByThread)
            .turn(&ChangeName::from(change))?;
        Ok(turn.ok_or("no turn")?)
    }

    fn now(&self) -> Outcome<Task> {
        Ok(self.store().load(&self.task)?)
    }
}

/// An opened change stands in the store with its author, its text and its groups, and waits for its reviewers at once.
/// Breaks: leave the groups out of the message; or let it wait for its author's own verdict first.
#[test]
fn an_opened_branch_waits_for_its_reviewers() -> Outcome {
    let desk = Desk::open()?;
    let opened = desk.opens_change("developer", &branch("brakes", HEAD)?)?;
    assert_eq!(opened.change.to_string(), "C-0001");
    assert_eq!(opened.before, None);
    let task = desk.now()?;
    let held = task.changes.get(&opened.change).ok_or("no change")?;
    assert_eq!(
        (held.branch.as_str(), &held.base, &held.head),
        ("brakes", &commit_id("b"), &commit_id(HEAD))
    );
    let name = ChangeName::from(opened.change);
    assert_eq!(
        task.self_reviewer(&name),
        Some(task.member_id("local_developer"))
    );
    assert!(
        desk.file("threads/C-0001.md")
            .contains("The pads are wider.")
    );
    let turn = desk.turn_of(opened.change)?;
    assert!(matches!(turn.asks, Some(Asks::Missing(_))));
    assert_eq!(turn.sha, Some(commit_id(HEAD)));
    assert!(
        turn.missing.contains(&vec![TEAM_LEAD.to_owned()]),
        "{turn:?}"
    );
    Ok(())
}

/// Applies what a command hands over, as the daemon does for `giver`.
struct Applier {
    store: Store,
    directory: Directory,
    giver: &'static str,
}

impl Way for Applier {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        let member: CompanySession = self.giver.parse().expect("a session");
        let asking = Asking {
            name: self.directory.name_of(&member),
            member: member.clone(),
            session: member,
        };
        let giver = Giver {
            asking: &asking,
            directory: &self.directory,
            store: self.store.reading(),
            conversation: &Untold,
        };
        let taken = self
            .store
            .take(handed, |handed| Ok::<_, Box<dyn Error>>(giver.may(handed)?));
        taken.map_err(|why| StoreError::NotTaken(why.to_string()))
    }
}

impl Desk {
    /// Its writes are applied as the daemon does it for `giver` from now on.
    pub(crate) fn applied_for(&mut self, giver: &'static str) -> Outcome {
        let applier = Applier {
            store: Store::folder(self.store().root()),
            directory: Directory::load(self.store().reading())?,
            giver,
        };
        self.handing(applier);
        Ok(())
    }
}

/// Break: let the daemon take no thread that is named by a change's number.
#[test]
fn a_change_is_opened_where_the_daemon_applies_the_writes() -> Outcome {
    let mut desk = Desk::open()?;
    desk.applied_for("local_developer")?;
    let opened = desk.opens_change("developer", &branch("brakes", HEAD)?)?;
    assert_eq!(opened.change.to_string(), "C-0001");
    assert!(
        desk.file("threads/C-0001.md")
            .contains("The pads are wider.")
    );
    Ok(())
}

/// With every group's approve at its head a change is ready to go in. Break: count its verdicts for a pull request alone.
#[test]
fn a_change_that_every_group_approves_waits_for_its_merge() -> Outcome {
    let desk = Desk::open()?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    for by in [("peer", "developer"), ("team-lead", TEAM_LEAD)] {
        desk.judges(by, change, (Decision::Approve, HEAD))?;
    }
    assert!(desk.turn_of(change)?.is_complete());
    Ok(())
}

/// The same branch opened again is the same change at its new head: a verdict on the old one counts no more, and
/// a `changes` there waits for its reader. Breaks: number it anew; read its head from the last verdict; or count a
/// verdict of another head.
#[test]
fn a_branch_opened_again_keeps_its_number_and_moves_its_head() -> Outcome {
    let desk = Desk::open()?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    desk.judges(("team-lead", TEAM_LEAD), change, (Decision::Approve, HEAD))?;
    desk.judges(("peer", "developer"), change, (Decision::Changes, HEAD))?;
    let again = desk.opens_change("developer", &branch("brakes", "c")?)?;
    assert_eq!(again.change, change);
    assert_eq!(again.before, Some(commit_id(HEAD)));
    let turn = desk.turn_of(change)?;
    assert_eq!(turn.sha, Some(commit_id("c")));
    let task = desk.now()?;
    let name = ChangeName::from(change);
    let there: Sha = commit_id("c");
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let counted = turns.ballots(&name.subject(), Some(&there), None)?;
    let counted: Vec<_> = counted
        .everyones()
        .map(|(_, verdict)| verdict.decision)
        .collect();
    assert_eq!(counted, []);
    let asking = task.asking(&name, &"developer".into());
    assert_eq!(asking.len(), 1);
    let back = desk.opens_change("developer", &branch("brakes", HEAD)?)?;
    assert_eq!(back.change, change);
    assert_eq!(
        desk.turn_of(change)?.sha,
        Some(commit_id(HEAD)),
        "a branch that went back to an earlier commit stands there"
    );
    Ok(())
}

/// Each change has a number of its own over all tasks. Break: count the changes of the one task alone.
#[test]
fn changes_are_numbered_over_all_tasks() -> Outcome {
    let desk = Desk::open()?;
    desk.opens_change("developer", &branch("brakes", HEAD)?)?;
    let beside = desk.staffed_beside()?.parse()?;
    let second =
        desk.co("developer")
            .open_change(&beside, &branch("lights", HEAD)?, TEXT)?;
    assert_eq!(second.change.to_string(), "C-0002");
    let refused = desk
        .co("developer")
        .open_change(&beside, &branch("brakes", HEAD)?, TEXT)
        .refused();
    assert_eq!(
        refused,
        format!("branch brakes is C-0001 of {}, an open task.", desk.task)
    );
    Ok(())
}

/// Nothing is written for a branch that cannot be a change. Breaks: drop any one of the checks.
#[test]
fn a_branch_that_cannot_be_a_change_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let good = branch("brakes", HEAD)?;
    let empty = Branch {
        files: Vec::new(),
        ..good.clone()
    };
    assert_eq!(
        desk.opens_change("developer", &empty).refused(),
        format!(
            "branch brakes changes no file from {}: commit the work first.",
            commit_id("b")
        )
    );
    let main = Branch {
        name: good.main.clone(),
        ..good.clone()
    };
    assert_eq!(
        desk.opens_change("developer", &main).refused(),
        "branch trunk is where changes go, and is none itself: put the work on a branch of its own."
    );
    let stores = Branch {
        name: "tasks".to_owned(),
        ..good.clone()
    };
    assert_eq!(
        desk.opens_change("developer", &stores).refused(),
        format!(
            "branch tasks of {REPO} holds the company's tasks, and `co` alone writes there: put the work on a branch of its own."
        )
    );
    let elsewhere = Branch {
        repo: "o/r".parse()?,
        ..good.clone()
    };
    assert_eq!(
        desk.opens_change("developer", &elsewhere).refused(),
        format!("o/r is not a repo of {} ({REPO}).", desk.task)
    );
    let says = |text: &str| desk.co("developer").open_change(desk.id(), &good, text);
    assert_eq!(says(" \n").refused(), "the change's text is empty.");
    assert_eq!(says(&token()).refused(), HOLDS_TOKEN);
    let stranger = desk.opens_change("stranger", &good).refused();
    assert!(stranger.contains("is not a member of"), "{stranger}");
    assert!(desk.now()?.changes.is_empty());
    desk.opens_change("developer", &good)?;
    let author = desk.now()?.names["local_developer"].clone();
    assert_eq!(
        desk.opens_change("peer", &good).refused(),
        format!(
            "branch brakes is C-0001, which {author} opened: its author alone opens it again. Your own branch needs another name: `git branch -m <name>`."
        )
    );
    Ok(())
}

/// A change is for the rows its author names, as a pull request is. Breaks: record the rows under another name; or
/// name `co pr link` for a change.
#[test]
fn a_change_is_for_the_rows_it_names() -> Outcome {
    let desk = Desk::open()?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    let author = desk.now()?.names["local_developer"].clone();
    let rows = format!(
        "| id | owner | files | state |\n|---|---|---|---|\n| A. work | {author} | a.rs | open |\n| B. work | \
         {author} | b.rs | open |\n"
    );
    std::fs::write(desk.path(TaskFile::Plan.name()), rows)?;
    let name = ChangeName::from(change);
    let asked = desk.co("developer").row_of(desk.id(), &name, None)?;
    let line = RowLine {
        task: desk.id(),
        change: &name,
        row: &asked,
    };
    assert_eq!(
        line.to_string(),
        format!(
            "You have several open rows in {0}: A, B. Name the one it is for: `co change open {0} --row <row>`.\n",
            desk.task
        )
    );
    let row = desk.co("developer").open_row(desk.id(), "A")?;
    let named = desk.co("developer").row_of(desk.id(), &name, Some(row))?;
    assert_alike!(named, RowOfPr::Named(vec!["A".into()]));
    assert_eq!(desk.now()?.rows_of(&name, Of::Any), ["A"]);
    Ok(())
}

/// The link of the pull request `number` of the company's repository.
fn url(number: u64) -> String {
    format!("https://github.com/{REPO}/pull/{number}")
}

/// The pull request `number`, which brings in the branch `name`.
fn link(number: u64, name: &str) -> Link {
    let mut pr = opened(pull(&url(number)), HEAD);
    pr.head_branch = name.to_owned();
    Link {
        pr,
        files: vec!["src/brakes.rs".to_owned()],
        default: None,
        pushed: None,
        coworkers: false,
        from: LinkedFrom {
            branch: Some(name.to_owned()),
            head: Some(commit_id(HEAD)),
        },
    }
}

/// The pull request of a change is a second name of it: what stood under the number stands under both, and it has the one
/// author and thread. Breaks: write a link of its own beside the change; or look a link up as itself alone.
#[test]
fn a_pull_request_of_the_branch_is_the_same_change() -> Outcome {
    let desk = Desk::open()?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    desk.judges(("team-lead", TEAM_LEAD), change, (Decision::Approve, HEAD))?;
    let before = desk.now()?.prs.len();
    let linked = desk.co("developer").link(&desk.task, &link(4, "brakes"))?;
    assert_eq!(linked.shows, Some(change));
    let (task, pr) = (linked.task, pull(&url(4)));
    assert_eq!(task.prs.len(), before, "{:?}", task.prs);
    assert!(task.linked_prs().any(|link| *link == pr));
    assert_eq!(task.self_reviewer(&pr), Some("local_developer"));
    let reviewed = task
        .turns(&mut NoCarry)
        .reviews(&pr, Some(&commit_id(HEAD)))?;
    assert_eq!(reviewed.into_keys().collect::<Vec<_>>(), [TEAM_LEAD]);
    let there = task.thread(&pr.subject());
    let named = task.thread(&ChangeName::from(change).subject());
    assert_eq!((there.len(), named.len()), (2, 2));
    let again = desk.co("developer").link(&desk.task, &link(4, "brakes"))?;
    assert_eq!(again.shows, None);
    assert_eq!(again.task.events.len(), task.events.len());
    Ok(())
}

/// What was given on a link before it became the link of a change counts on for the change, the author's own verdict too.
/// Breaks: leave the link's thread where it was; or stop at a pull request that is linked already.
#[test]
fn a_verdict_given_on_the_link_before_still_counts() -> Outcome {
    let desk = Desk::open()?;
    let pr = pull(&url(4));
    desk.write_as(
        "developer",
        PrLinked {
            url: pr.clone().into(),
            author: String::new(),
        },
    )?;
    for (key, role) in [("developer", "developer"), ("team-lead", TEAM_LEAD)] {
        desk.write_as(
            key,
            Verdict {
                subject: pr.subject().into(),
                sha: Some(commit_id(HEAD)),
                ..verdict_of(role, Decision::Approve)
            },
        )?;
    }
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    let linked = desk.co("developer").link(&desk.task, &link(4, "brakes"))?;
    assert_eq!(linked.shows, Some(change));
    let (task, name) = (linked.task, ChangeName::from(change));
    assert!(task.self_reviewed(&name));
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let head = commit_id(HEAD);
    assert!(turns.own(&name, Some(&head))?.is_some());
    let reviewed = turns.reviews(&name, Some(&head))?;
    assert_eq!(reviewed.into_keys().collect::<Vec<_>>(), [TEAM_LEAD]);
    Ok(())
}

/// Break: look under the link alone, or under the change's number alone, for what a team lead let pass, so that its merge waits
/// for the lints again.
#[test]
fn a_file_let_pass_counts_before_and_after_the_link_shows_a_change() -> Outcome {
    let desk = Desk::open()?;
    let pr = pull(&url(4));
    let linked = PrLinked {
        url: pr.clone().into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let lets_pass = |file: &str| {
        let lints = ["free-function".to_owned()].into();
        let passed = LintsPassed {
            url: pr.clone().into(),
            sha: None,
            files: UnreadFiles([(file.to_owned(), lints)].into()),
            because: "no such crate".to_owned(),
        };
        desk.write_as("team-lead", passed)
    };
    lets_pass("a.rs")?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    let linked = desk.co("developer").link(&desk.task, &link(4, "brakes"))?;
    assert_eq!(linked.shows, Some(change));
    lets_pass("b.rs")?;
    let passed = desk.co("developer").lints_passed(&pr, &HEAD.parse()?)?;
    assert_eq!(passed.0.into_keys().collect::<Vec<_>>(), ["a.rs", "b.rs"]);
    Ok(())
}

/// A change has one link, by its author and on its task. Breaks: drop any one of the checks.
#[test]
fn a_second_link_of_a_change_is_refused() -> Outcome {
    let desk = Desk::open()?;
    desk.opens_change("developer", &branch("brakes", HEAD)?)?;
    let author = desk.now()?.names["local_developer"].clone();
    let links = |key: &str, task: &str, number: u64| {
        desk.co(key)
            .link(task, &link(number, "brakes"))
            .map(|linked| linked.shows)
    };
    assert_eq!(
        links("peer", &desk.task, 4).refused(),
        format!("{author} opened C-0001: its author alone links its pull request.")
    );
    let beside = desk.staffed_beside()?;
    assert_eq!(
        links("developer", &beside, 4).refused(),
        format!("branch brakes is C-0001 of {}, an open task.", desk.task)
    );
    links("developer", &desk.task, 4)?;
    assert_eq!(
        links("developer", &desk.task, 5).refused(),
        format!("{} shows C-0001: a change has one pull request.", url(4))
    );
    let other = desk.co("developer").link(&desk.task, &link(6, "lights"))?;
    assert_eq!(other.shows, None);
    Ok(())
}

/// A carry whose base branch holds the base of no verdict, or of each.
struct Based(bool);

impl Carries for Based {
    type Error = fmt::Error;
    fn heads(&mut self, _: &PullRequestRef, _: &Sha) -> Result<Vec<Sha>, fmt::Error> {
        Ok(Vec::new())
    }
    fn kept(
        &mut self,
        _: &PullRequestRef,
        _: &Sha,
        _: &Verdict,
    ) -> Result<bool, fmt::Error> {
        Ok(false)
    }
    fn on_base(&mut self, _: &PullRequestRef, _: &Verdict) -> Result<bool, fmt::Error> {
        Ok(self.0)
    }
    fn reads_on(
        &mut self,
        _: &PullRequestRef,
        _: &Verdict,
        _: &Verdict,
    ) -> Result<bool, fmt::Error> {
        Ok(true)
    }
    fn hold(&mut self, _: bool) {}
    fn expect(&mut self, _: &[&PullRequestRef]) {}
    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// An approve given on a change from a commit that the base branch does not hold counts nothing on its pull request.
/// Break: count an approve wherever it was given from.
#[test]
fn an_approve_from_another_base_counts_nothing_on_the_request() -> Outcome {
    let desk = Desk::open()?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    desk.judges(("team-lead", TEAM_LEAD), change, (Decision::Approve, HEAD))?;
    let task = desk
        .co("developer")
        .link(&desk.task, &link(4, "brakes"))?
        .task;
    let (pr, head) = (pull(&url(4)), commit_id(HEAD));
    for (holds, counted) in [(true, 1), (false, 0)] {
        for by_number in [true, false] {
            let mut carry = Based(holds);
            let mut turns = task.turns(&mut carry);
            let reviews = match by_number {
                true => turns.reviews(&ChangeName::from(change), Some(&head))?,
                false => turns.reviews(&pr, Some(&head))?,
            };
            assert_eq!(reviews.len(), counted, "{holds} {by_number}");
        }
    }
    Ok(())
}

/// A request that is linked for a row before it shows a change opened without one brings its row along. Break: forget the
/// rows of the link.
#[test]
fn the_rows_of_a_link_become_the_change_s() -> Outcome {
    let desk = Desk::open()?;
    let pr = pull(&url(4));
    desk.write_as(
        "developer",
        PrLinked {
            url: pr.clone().into(),
            author: String::new(),
        },
    )?;
    let author = desk.now()?.names["local_developer"].clone();
    let rows = format!(
        "| id | owner | files | state |\n|---|---|---|---|\n| A. work | {author} | a.rs | open |\n"
    );
    std::fs::write(desk.path(TaskFile::Plan.name()), rows)?;
    let row = desk.co("developer").open_row(desk.id(), "A")?;
    desk.co("developer")
        .row_of(desk.id(), &pr.name(), Some(row))?;
    let change = desk
        .opens_change("developer", &branch("brakes", HEAD)?)?
        .change;
    let name = ChangeName::from(change);
    assert!(desk.now()?.rows_of(&name, Of::Any).is_empty());
    let linked = desk.co("developer").link(&desk.task, &link(4, "brakes"))?;
    assert_eq!(linked.shows, Some(change));
    assert_eq!(linked.task.rows_of(&name, Of::Any), ["A"]);
    assert!(linked.task.requests_of("A", Of::Work).eq([&name]));
    Ok(())
}

/// Who linked a request goes on as its author when it becomes the link of their change, whatever position its paths ask.
/// Break: refuse a position that its paths ask to whoever linked it, as to one who corrects its author.
#[test]
fn an_author_whose_position_a_request_needs_shows_the_change_by_it() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("arch-b", "architect", "claude")?;
    let change = desk
        .opens_change("architect", &branch("brakes", HEAD)?)?
        .change;
    desk.write_as(
        "architect",
        PrLinked {
            url: pull(&url(4)).into(),
            author: String::new(),
        },
    )?;
    let mut roles = link(4, "brakes");
    roles.files = vec!["build/roles.toml".to_owned()];
    let linked = desk.co("architect").link(&desk.task, &roles)?;
    assert_eq!(linked.shows, Some(change));
    Ok(())
}
