//! test_task.py's link, hold and tag cases: which checkout and member link a PR, the base where only the owner's
//! account moves one, the review group only its author holds, a hold's order, and a tag's groups.

use std::collections::BTreeSet;

use co_core::company::{APP_LOGIN, OWNER, OWNER_LOGIN};
use co_core::{
    Assigned, Build, Config, Decision, GateName, PrLinked, PrSettled, PullRequestRef, ReposAdded, Scope, Verdict,
};
use co_fixtures::pr;
use co_fixtures::tasks::{HEAD, REPO, URL, step, verdict_of};
use co_github::{Login, PullRequest};
use co_review::link::{Link, LinkedFrom, Linking};
use co_store::task::{NoCarry, Step, Task, Tasks};

use crate::fixture::{Desk, Outcome, Refused, SECOND_REPO};

/// The second PR the cases link.
const OTHER: &str = pr!(10);

/// A PR of [`SECOND_REPO`], where only the owner's account moves a base.
const SECOND: &str = "https://github.com/acme/infra/pull/10";

/// A third PR, linked to no task.
const STRAY: &str = pr!(11);

/// The repo a release PR is opened in.
const RELEASED: &str = "acme-labs/station";

/// PRs as `co pr link` reads them: GitHub's answer and the member's checkout.
struct Pr;

impl Pr {
    /// `url` at `HEAD` from the branch `feature`, which the App opened on `main`, linked from that branch.
    fn at(url: &str) -> Outcome<Link> {
        Pr::on(url, "feature", &[])
    }

    /// `url` at `HEAD` from `branch`, which the App opened on `main` changing `files`, linked from that branch.
    fn on(url: &str, branch: &str, files: &[&str]) -> Outcome<Link> {
        let mut pr = PullRequest::open(url.parse()?, HEAD);
        pr.head_branch = branch.to_owned();
        Ok(Link {
            pr,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            default: None,
            from: LinkedFrom {
                branch: Some(branch.to_owned()),
                head: Some(HEAD.to_owned()),
            },
        })
    }

    /// `url` from `feature`, which `author`, a person, opened on `base`, in a repo whose default branch is `main`.
    fn by(url: &str, author: &str, base: &str) -> Outcome<Link> {
        let mut link = Pr::at(url)?;
        link.pr.author = Login::from(author);
        link.pr.bot = false;
        link.pr.base = base.to_owned();
        link.default = Some("main".to_owned());
        Ok(link)
    }

    /// `role`'s approve of `url` at `HEAD`, a review of typed fields when it says what it `read`.
    fn approve(url: &str, role: &str, read: Option<Scope>) -> Verdict {
        Verdict {
            subject: url.to_owned(),
            read,
            ..verdict_of(role, Decision::Approve)
        }
    }

    /// `url` as `PullRequestRef`.
    fn of(url: &str) -> Outcome<PullRequestRef> {
        Ok(url.parse()?)
    }
}

/// test_link_rejects_foreign_repo_and_second_task: a PR of a repo the task does not work in does not link. Break: drop
/// the repo check, and the foreign PR links.
#[test]
fn a_pr_of_another_repo_does_not_link() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk
        .co("developer")
        .link(&desk.task, &Pr::at("https://github.com/o/r/pull/1")?)
        .refused();
    assert_eq!(refusal, format!("o/r is not a repo of {} ({REPO}).", desk.task));
    Ok(())
}

/// A desk whose task names the security auditor, a reviewer, as the author of [`OTHER`], with its typed
/// approve there.
fn mislinked() -> Outcome<Desk> {
    let desk = Desk::open()?;
    let linked = PrLinked {
        url: OTHER.to_owned(),
        author: String::new(),
    };
    desk.write_as("security-auditor", linked)?;
    desk.write_as(
        "security-auditor",
        Pr::approve(OTHER, "security-auditor", Some(Scope::Whole)),
    )?;
    Ok(desk)
}

/// What a task says of [`OTHER`].
trait OnOther {
    /// The positions whose review of it counts at `HEAD`.
    fn reviewed(&self) -> Vec<&str>;
}

impl OnOther for Task {
    fn reviewed(&self) -> Vec<&str> {
        let Ok(reviews) = self.turns(&mut NoCarry).reviews(OTHER, Some(HEAD));
        reviews.into_keys().collect()
    }
}

/// A reviewer linked the PR and became its author. Its author links it on the same task and
/// takes the entry, and its verdict is then the self-review. Break: refuse a PR the task links to another member.
#[test]
fn an_author_takes_its_pr_from_the_reviewer_who_linked_it() -> Outcome {
    let desk = mislinked()?;
    assert_eq!(
        desk.co("developer").may_link(&desk.task, &Pr::of(OTHER)?)?,
        Linking::Corrects("local_security-auditor".to_owned())
    );
    let task = desk.co("developer").link(&desk.task, &Pr::at(OTHER)?)?.task;
    assert_eq!(task.self_reviewer(OTHER), Some("local_developer"));
    desk.write_as("developer", Pr::approve(OTHER, "developer", None))?;
    let task = desk.store().load(&desk.task)?;
    let Ok(own) = task.turns(&mut NoCarry).own(OTHER, Some(HEAD));
    assert_eq!(own.map(|own| own.role.as_str()), Some("developer"));
    assert_eq!(task.reviewed(), Vec::<&str>::new());
    Ok(())
}

/// A verdict given as the PR's author is no review of it, whoever is its author now: the reviewer who linked the PR
/// records its review again. Break: count each verdict of a member that is not the author now.
#[test]
fn a_replaced_author_s_verdict_is_no_review_until_it_reviews_again() -> Outcome {
    let desk = mislinked()?;
    let task = desk.co("developer").link(&desk.task, &Pr::at(OTHER)?)?.task;
    assert_eq!(task.reviewed(), Vec::<&str>::new());
    desk.write_as(
        "security-auditor",
        Pr::approve(OTHER, "security-auditor", Some(Scope::Whole)),
    )?;
    assert_eq!(desk.store().load(&desk.task)?.reviewed(), ["security-auditor"]);
    Ok(())
}

/// Who takes no PR from the member recorded as its author: a member that reviewed it, the author's peer, a position its
/// paths need a review of, and anybody after the recorded author's self-review. Break: drop one of the four checks.
#[test]
fn a_reviewer_takes_no_pr_and_nobody_a_self_reviewed_one() -> Outcome {
    let desk = Desk::open()?;
    let by = |why: &str| format!("{URL} is already linked to {} by dry-developer, {why}.", desk.task);
    let reviews = by("and you review it, so you are not its author");
    let peer = desk.co("peer").link(&desk.task, &Pr::at(URL)?).refused();
    assert_eq!(peer, reviews);
    desk.write_as(
        "security-auditor",
        Pr::approve(URL, "security-auditor", Some(Scope::Whole)),
    )?;
    let reviewed = desk.co("security-auditor").link(&desk.task, &Pr::at(URL)?).refused();
    assert_eq!(reviewed, reviews);
    let seat = desk
        .co("architect")
        .link(&desk.task, &Pr::on(URL, "feature", &["build/roles.toml"])?)
        .refused();
    let asked = format!(
        "{URL} is already linked to {}, and needs architect review, your position: its author corrects the link.",
        desk.task
    );
    assert_eq!(seat, asked);
    desk.write_as("developer", Pr::approve(URL, "developer", None))?;
    let confirmed = desk
        .co("architect")
        .link(&desk.task, &Pr::on(URL, "feature", &["docs/flow.md"])?)
        .refused();
    assert_eq!(confirmed, by("who gave its self-review"));
    Ok(())
}

/// A merged PR, and one an outside author opened, keep their entry. Break: correct a PR whatever became of it.
#[test]
fn a_settled_pr_and_an_outside_author_s_keep_their_entry() -> Outcome {
    let desk = Desk::open()?;
    let already = |url: &str| format!("{url} is already linked to {}.", desk.task);
    desk.co("developer")
        .link(&desk.task, &Pr::by(OTHER, "someone", "main")?)?;
    let outside = desk
        .co("architect")
        .link(&desk.task, &Pr::by(OTHER, "someone", "main")?);
    assert_eq!(outside.refused(), already(OTHER));
    let settled = PrSettled {
        url: URL.to_owned(),
        state: "merged".to_owned(),
    };
    desk.write_as("manager", settled)?;
    let merged = desk.co("architect").link(&desk.task, &Pr::at(URL)?);
    assert_eq!(merged.refused(), already(URL));
    Ok(())
}

/// Names: the member who linked a PR links it to the same task again: the store answers that it is linked, and the
/// link writes nothing. Break: refuse it as already linked.
#[test]
fn a_member_linking_its_own_pr_again_writes_nothing() -> Outcome {
    let desk = Desk::open()?;
    let before = desk.file("events.jsonl");
    assert_eq!(
        desk.co("developer").may_link(&desk.task, &Pr::of(URL)?)?,
        Linking::Again
    );
    desk.co("developer").link(&desk.task, &Pr::at(URL)?)?;
    assert_eq!(desk.file("events.jsonl"), before);
    Ok(())
}

/// A closed task takes no link; the manager opens a new one. Break: drop the open check, and the PR links to the
/// closed task.
#[test]
fn a_closed_task_takes_no_link() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("manager", step(Step::Done, "stopped: the review was sent"))?;
    let refusal = desk.co("developer").link(&desk.task, &Pr::at(OTHER)?).refused();
    let task = &desk.task;
    assert_eq!(
        refusal,
        format!("{task} is closed; link {OTHER} to an open task; the manager opens one.")
    );
    assert!(!desk.store().load(task)?.prs.contains_key(OTHER));
    Ok(())
}

/// test_link_from_the_prs_own_branch: a checkout of another branch is not the PR's author's. Break: drop the branch
/// check, and the peer's review checkout links the PR as its author.
#[test]
fn a_pr_links_from_its_own_branch() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::on(OTHER, "feature-b", &[])?;
    link.from.branch = Some("peer-review".to_owned());
    let refusal = desk.co("peer").link(&desk.task, &link).refused();
    assert_eq!(
        refusal,
        format!(
            "only its author links {OTHER}, from the checkout of its branch feature-b; this one is on peer-review."
        )
    );
    Ok(())
}

/// A review's checkout is detached at the head and makes nobody the PR's author. Break: let a detached checkout at the
/// head link a PR of the company's own.
#[test]
fn a_detached_checkout_links_no_pr_of_the_company_s_own() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::on(OTHER, "feature-b", &[])?;
    link.from.branch = None;
    let refusal = desk.co("security-auditor").link(&desk.task, &link).refused();
    assert_eq!(
        refusal,
        format!(
            "only its author links {OTHER}, from the checkout of its branch feature-b; this one is on no branch at \
             aaaaaaa."
        )
    );
    assert!(!desk.store().load(&desk.task)?.prs.contains_key(OTHER));
    Ok(())
}

/// test_link_from_a_detached_checkout_of_the_prs_head: an outside author's PR, whose linker is not its author, links
/// from a detached checkout only at its head commit, and not from a checkout of another branch at that commit. Break:
/// let a detached checkout at any commit link, and the unread or other head links.
#[test]
fn a_detached_checkout_links_an_outside_author_s_pr_only_at_its_head() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::by(OTHER, "someone", "main")?;
    link.pr.head_sha = "2".repeat(40);
    let checkout = |branch: Option<&str>, head: Option<&str>| LinkedFrom {
        branch: branch.map(str::to_owned),
        head: head.map(str::to_owned),
    };
    for (here, on) in [
        (checkout(None, None), "no branch at an unknown commit"),
        (checkout(None, Some(&"1".repeat(40))), "no branch at 1111111"),
        (checkout(Some("main"), Some(&"2".repeat(40))), "main"),
    ] {
        link.from = here;
        let refusal = desk.co("developer").link(&desk.task, &link).refused();
        let asked = format!(
            "link {OTHER} from the checkout of its branch feature, or a detached checkout of its head 2222222; this \
             one is on {on}."
        );
        assert_eq!(refusal, asked);
    }
    link.from = checkout(None, Some(&"2".repeat(40)));
    let task = desk.co("developer").link(&desk.task, &link)?.task;
    assert_eq!(task.outside.get(OTHER).map(String::as_str), Some("someone"));
    Ok(())
}

/// Linkroute: the link that gives a task with no route co's own says so, and a later link of the routed task does
/// not; neither does a link of a task its manager routed. Break: report `routed` from the route the task holds after
/// the link, and the second link says so again.
#[test]
fn only_the_link_that_routes_a_task_says_it_routed_it() -> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&[])?;
    assert!(desk.co("developer").link(&task_id, &Pr::at(OTHER)?)?.routed);
    assert!(!desk.co("developer").link(&task_id, &Pr::at(STRAY)?)?.routed);
    let routed = desk.fresh(&["security-auditor"])?;
    desk.co("manager").step(&routed, Step::Triage, "")?;
    desk.co("manager")
        .route(&routed, &BTreeSet::from(["security".to_owned()]))?;
    let elsewhere = pr!(12);
    assert!(!desk.co("developer").link(&routed, &Pr::at(elsewhere)?)?.routed);
    Ok(())
}

/// test_a_pr_an_open_task_links_cannot_link_to_another: an open task keeps its PR. Break: look the PR up in the
/// linking task alone, and the peer links PR 9 to the later task too.
#[test]
fn a_pr_an_open_task_links_cannot_link_to_another() -> Outcome {
    let desk = Desk::open()?;
    let later = desk.later_task()?;
    let refusal = desk.co("peer").link(&later, &Pr::at(URL)?).refused();
    assert_eq!(refusal, format!("{URL} is already linked to {}.", desk.task));
    Ok(())
}

/// test_a_closed_tasks_pr_links_to_a_new_task_which_then_owns_it: once its task closes, a PR links to a new one,
/// which then owns it. Break: refuse a PR any task links, and the later task's link is refused.
#[test]
fn a_closed_tasks_pr_links_to_a_new_task_which_then_owns_it() -> Outcome {
    let desk = Desk::open()?;
    let later = desk.later_task()?;
    desk.write_as("manager", step(Step::Done, "stopped: the review was sent"))?;
    desk.co("peer").link(&later, &Pr::at(URL)?)?;
    let listing = desk.store().tasks()?;
    let owner = listing.task_of(URL).map(|task| task.id.as_str());
    assert_eq!(
        owner,
        Some(later.as_str()),
        "the open task owns the PR, not the closed one"
    );
    Ok(())
}

/// test_the_only_staffed_release_operator_cannot_link_its_own_release_pr: rel opened the release, so
/// no release-operator but its author was left to review it. Break: drop the only-reviewer check,
/// and rel links its own release PR.
#[test]
fn the_only_staffed_release_operator_cannot_link_its_own_release_pr() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as(
        "manager",
        ReposAdded {
            repos: vec![RELEASED.to_owned()],
        },
    )?;
    let assigned = Assigned {
        role: "release-operator".to_owned(),
        member: "local_rel".to_owned(),
        name: "rel-1".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_as("manager", assigned)?;
    desk.hire("rel", "release-operator", "claude")?;
    let url = format!("https://github.com/{RELEASED}/pull/82");
    let files = ["deploy/api.yaml", "Cargo.lock"];
    let release = Pr::on(&url, "release", &files)?;
    let refusal = desk.co("rel").link(&desk.task, &release).refused();
    let asked = format!(
        "{url} needs release-operator review, and rel is the only release-operator: a developer opens the PR and \
         links it; you review it."
    );
    assert_eq!(refusal, asked);
    desk.co("developer").link(&desk.task, &release)?;
    let config = Config::load(&Build::compiled())?;
    let required = config.required(&Pr::of(&url)?.repo, &release.files, GateName::Merge, &[]);
    assert!(required.contains(&vec!["release-operator".to_owned()]), "{required:?}");
    Ok(())
}

/// test_the_only_staffed_architect_cannot_link_its_own_pr_on_a_design_path: a design path needs an architect, and the
/// only one is the author; a path without one links. Break: drop the only-reviewer check, and the design path links.
#[test]
fn the_only_staffed_architect_cannot_link_its_own_pr_on_a_design_path() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("architect", "architect", "claude")?;
    let refusal = desk
        .co("architect")
        .link(&desk.task, &Pr::on(OTHER, "feature", &["build/roles.toml"])?)
        .refused();
    assert!(
        refusal.starts_with(&format!(
            "{OTHER} needs architect review, and architect is the only architect"
        )),
        "{refusal}"
    );
    desk.co("architect")
        .link(&desk.task, &Pr::on(OTHER, "feature", &["docs/flow.md"])?)?;
    Ok(())
}

/// test_the_only_staffed_architect_links_an_outside_authors_pr_on_a_design_path: an outside author's PR has no
/// self-review, so its linker's review counts; its login is recorded. Break: run the only-reviewer check on an outside
/// PR, and the architect's link is refused.
#[test]
fn the_only_staffed_architect_links_an_outside_authors_pr_on_a_design_path() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("architect", "architect", "claude")?;
    let mut link = Pr::by(OTHER, "someone", "main")?;
    link.files = vec!["build/roles.toml".to_owned()];
    let task = desk.co("architect").link(&desk.task, &link)?.task;
    assert_eq!(task.outside.get(OTHER).map(String::as_str), Some("someone"));
    Ok(())
}

/// test_a_second_staffed_holder_of_the_position_lets_the_link_through: a reviewer holds the developer position too,
/// so a second holder leaves a developer's PR reviewable. Break: match the reviewer's role as is, and the link stays
/// refused after rev-9's hire.
#[test]
fn a_second_staffed_holder_of_the_position_lets_the_link_through() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("developer", "developer", "claude")?;
    let link = Pr::on(OTHER, "feature", &["docs/flow.md"])?;
    let refusal = desk.co("developer").link(&desk.task, &link).refused();
    assert!(
        refusal.starts_with(&format!(
            "{OTHER} needs developer review, and developer is the only developer"
        )),
        "{refusal}"
    );
    desk.hire("rev-9", "reviewer", "claude")?;
    desk.co("developer").link(&desk.task, &link)?;
    Ok(())
}

/// In the second repo only the owner's
/// account moves a base, so the App's stacked PR would wait forever. Break: drop the base check, and the stacked PR
/// links.
#[test]
fn where_only_the_owners_account_moves_a_base_a_stacked_pr_does_not_link() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let mut link = Pr::by(SECOND, APP_LOGIN, "t1-base")?;
    link.pr.bot = true;
    let refusal = desk.co("developer").link(&desk.task, &link).refused();
    let asked = format!(
        "{SECOND} is based on t1-base, and only {OWNER}'s account moves a base in {SECOND_REPO}, so nothing is \
         stacked there: open it from main; the team lead orders its merge after another PR with co pr hold {} \
         {SECOND} --until <that PR>.",
        desk.task
    );
    assert_eq!(refusal, asked);
    link.pr.base = "main".to_owned();
    let task = desk.co("developer").link(&desk.task, &link)?.task;
    assert!(task.prs.contains_key(SECOND));
    Ok(())
}

/// The owner's and an outside author's accounts move their own bases. Break: drop the opener-login check, and the
/// owner's stacked PR is refused.
#[test]
fn the_owners_and_an_outside_authors_stacked_prs_link_where_only_the_owners_account_moves_a_base() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    for (number, author) in [(10, OWNER_LOGIN), (11, "someone")] {
        let url = format!("https://github.com/{SECOND_REPO}/pull/{number}");
        let task = desk
            .co("developer")
            .link(&desk.task, &Pr::by(&url, author, "t1-base")?)?
            .task;
        assert!(task.prs.contains_key(&url), "{author}");
    }
    Ok(())
}

/// test_a_stacked_pr_links_where_its_author_moves_the_base: in the company's repo the App moves its own bases.
/// Break: refuse every stacked PR, and this one is refused.
#[test]
fn a_stacked_pr_links_where_its_author_moves_the_base() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::at(OTHER)?;
    link.pr.base = "t1-base".to_owned();
    link.default = Some("main".to_owned());
    let task = desk.co("developer").link(&desk.task, &link)?.task;
    assert!(task.prs.contains_key(OTHER));
    Ok(())
}

/// test_a_hold_names_another_linked_pr_that_is_not_held_itself: a hold waits on another PR an open task links, one
/// not held itself, and only the team lead or the manager holds. Break: drop the held-itself check, and PR 10 is held
/// until PR 9, which waits on PR 10.
#[test]
fn a_hold_names_another_linked_pr_that_is_not_held_itself() -> Outcome {
    let desk = Desk::open()?;
    desk.co("developer").link(&desk.task, &Pr::at(OTHER)?)?;
    let (pr, other, stray) = (Pr::of(URL)?, Pr::of(OTHER)?, Pr::of(STRAY)?);
    let refusal = desk.co("team-lead").hold(&desk.task, &pr, &stray).refused();
    let asked = format!("{STRAY} is not linked to an open task, so nothing reads when it settles; link it first.");
    assert_eq!(refusal, asked);
    let refusal = desk.co("team-lead").hold(&desk.task, &pr, &pr).refused();
    assert_eq!(refusal, format!("{URL} waits on itself; name the PR that lands first."));
    let refusal = desk.co("developer").hold(&desk.task, &pr, &other).refused();
    assert!(refusal.starts_with("this belongs to team-lead or manager"), "{refusal}");
    let refusal = desk.co("team-lead").hold(&desk.task, &stray, &other).refused();
    assert_eq!(refusal, format!("{STRAY} is no open PR of {}.", desk.task));
    let task = desk.co("team-lead").hold(&desk.task, &pr, &other)?;
    assert_eq!(task.holds.get(URL).map(String::as_str), Some(OTHER));
    let refusal = desk.co("manager").hold(&desk.task, &other, &pr).refused();
    assert_eq!(
        refusal,
        format!("{URL} is held until {OTHER}; hold {OTHER} until {OTHER} instead.")
    );
    Ok(())
}

/// A hold on a PR that already settled would never end in a merge order; the held PR merges now. Break: drop the
/// settled check, and PR 9 waits on a merged PR.
#[test]
fn a_hold_on_a_settled_pr_is_refused() -> Outcome {
    let desk = Desk::open()?;
    desk.co("developer").link(&desk.task, &Pr::at(OTHER)?)?;
    let settled = PrSettled {
        url: OTHER.to_owned(),
        state: "merged".to_owned(),
    };
    desk.write_as("manager", settled)?;
    let refusal = desk
        .co("team-lead")
        .hold(&desk.task, &Pr::of(URL)?, &Pr::of(OTHER)?)
        .refused();
    assert_eq!(refusal, format!("{OTHER} has already settled; merge {URL}."));
    Ok(())
}

/// test_a_tag_only_its_authors_position_could_review_is_refused_and_an_untag_takes_its_groups_back.
/// `link` refused this through a path, and `tag` let it through. A tag joins its groups to the ones a verdict
/// recorded, and an untag takes them back. Break: drop the only-reviewer check from `tag`, and the design tag goes
/// through.
#[test]
fn a_tag_only_its_authors_position_could_review_is_refused_and_an_untag_takes_its_groups_back() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("architect", "architect", "claude")?;
    let link = Pr::on(OTHER, "feature", &["src/usage.rs"])?;
    desk.co("architect").link(&desk.task, &link)?;
    let other = Pr::of(OTHER)?;
    let refusal = desk.co("team-lead").tag(&other, "design").refused();
    assert!(
        refusal.starts_with(&format!(
            "{OTHER} needs architect review, and architect is the only architect"
        )),
        "{refusal}"
    );
    let task = desk.co("team-lead").tag(&other, "security")?;
    let required = task.required_at(OTHER, &task.thread(OTHER), Some(HEAD));
    assert!(required.is_empty(), "no write recorded the PR's groups: {required:?}");
    let review = Verdict {
        subject: OTHER.to_owned(),
        required: vec![vec!["developer".to_owned()]],
        ..verdict_of("architect", Decision::Approve)
    };
    desk.write_as("architect", review)?;
    let task = desk.store().load(&desk.task)?;
    let required = task.required_at(OTHER, &task.thread(OTHER), Some(HEAD));
    let groups = |names: &[&str]| -> Vec<Vec<String>> { names.iter().map(|name| vec![(*name).to_owned()]).collect() };
    assert_eq!(required, groups(&["developer", "security-auditor"]));
    let refusal = desk.co("team-lead").untag(&other, "performance").refused();
    assert_eq!(
        refusal,
        format!("{OTHER} carries no tag 'performance'; its tags: security.")
    );
    let task = desk.co("team-lead").untag(&other, "security")?;
    let required = task.required_at(OTHER, &task.thread(OTHER), Some(HEAD));
    assert_eq!(task.tags.get(OTHER).cloned().unwrap_or_default(), Vec::<String>::new());
    assert_eq!(required, groups(&["developer"]));
    let refusal = desk.co("team-lead").untag(&other, "security").refused();
    assert_eq!(refusal, format!("{OTHER} carries no tag 'security'; its tags: none."));
    Ok(())
}

/// A tag names an importance of routing.toml, a tag the PR carries writes nothing, and only the team lead of an open
/// PR's task tags it. Break: append every tag, and the second security tag writes a second event.
#[test]
fn a_tag_names_a_known_importance_once_for_an_open_pr() -> Outcome {
    let desk = Desk::open()?;
    let pr = Pr::of(URL)?;
    let refusal = desk.co("team-lead").tag(&pr, "urgent").refused();
    assert_eq!(
        refusal,
        "no importance 'urgent'; tag one of design, security, performance, deployability, gate."
    );
    let refusal = desk.co("developer").tag(&pr, "security").refused();
    assert!(refusal.starts_with("this belongs to team-lead"), "{refusal}");
    let refusal = desk.co("team-lead").tag(&Pr::of(STRAY)?, "security").refused();
    assert_eq!(
        refusal,
        format!("{STRAY} is no open PR of an open task; link it first.")
    );
    let events = desk.co("team-lead").tag(&pr, "security")?.events.len();
    let task = desk.co("team-lead").tag(&pr, "security")?;
    assert_eq!(
        (task.events.len(), task.tags.get(URL).cloned()),
        (events, Some(vec!["security".to_owned()]))
    );
    Ok(())
}

impl Desk {
    /// A second task, after the staffed one, with the peer as its developer.
    fn later_task(&self) -> Outcome<String> {
        let later = self.open_task("Review again")?;
        let assigned = Assigned {
            role: "developer".to_owned(),
            member: "local_peer".to_owned(),
            name: "dry-peer".to_owned(),
            repo: None,
            reviews: String::new(),
        };
        self.write_to(&later, "manager", assigned)?;
        Ok(later)
    }
}
