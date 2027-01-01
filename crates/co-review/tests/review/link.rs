//! `co pr link`, `hold` and `tag`: which checkout and member link a PR, the base where only the owner's
//! account moves one, the review group only its author holds, a hold's order, and a tag's groups.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Assigned,
    Build,
    Config,
    Decision,
    GateName,
    NamesChange as _,
    Paused,
    PrJoined,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    PushRef,
    ReposAdded,
    Scope,
    Subject,
    TakeSaid,
    Taken,
    TaskId,
    Verdict,
    WATCHER,
    company::OWNER,
};
use co_fixtures::{
    assert_alike,
    github::{
        APP_LOGIN,
        FakeGitHub,
        OWNER_LOGIN,
        opened,
    },
    pr,
    settings::nobody,
    tasks::{
        BASE_TIP,
        HEAD,
        REPO,
        URL,
        commit_id,
        pull,
        step,
        subject,
        verdict_of,
    },
};
use co_github::{
    Compare,
    FileDiff,
    Login,
};
use co_review::{
    company::CompanyError,
    link::{
        Link,
        LinkedFrom,
        Linking,
    },
    look::OneLine,
    pr_row::{
        JoinInto,
        JoinedRows,
        RowLine,
        RowOfPr,
    },
};
use co_store::{
    order::Subtask,
    roster::{
        Change,
        Session,
    },
    task::{
        NoCarry,
        Of,
        RequestKind,
        Step,
        Task,
        Tasks,
    },
};
use co_sys::Used;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    SECOND_REPO,
    member,
};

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
        let mut pr = opened(url.parse()?, HEAD);
        pr.head_branch = branch.to_owned();
        Ok(Link {
            pr,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            default: None,
            pushed: None,
            coworkers: false,
            from: LinkedFrom {
                branch: Some(branch.to_owned()),
                head: Some(commit_id(HEAD)),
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
            subject: subject(url).into(),
            read,
            ..verdict_of(role, Decision::Approve)
        }
    }

    /// `url` as `PullRequestRef`.
    fn of(url: &str) -> Outcome<PullRequestRef> {
        Ok(url.parse()?)
    }
}

/// A PR of a repo the task does not work in does not link. Break: drop
/// the repo check, and the foreign PR links.
#[test]
fn a_pr_of_another_repo_does_not_link() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk
        .co("developer")
        .link(&desk.task, &Pr::at("https://github.com/o/r/pull/1")?)
        .refused();
    assert_eq!(
        refusal,
        format!("o/r is not a repo of {} ({REPO}).", desk.task)
    );
    Ok(())
}

/// Breaks: record the link while only asking whether it would stand; or pass one that the link refuses.
#[test]
fn a_link_is_tried_without_a_write() -> Outcome {
    let desk = Desk::open()?;
    let link = Pr::at(OTHER)?;
    let mut co = desk.co("developer");
    assert!(co.unlinkable(&desk.task, &link).is_none());
    assert!(
        !desk
            .store()
            .load(&desk.task)?
            .prs
            .contains_key(&pull(OTHER))
    );

    let elsewhere = LinkedFrom {
        branch: Some("another".to_owned()),
        ..link.from.clone()
    };
    let link = Link {
        from: elsewhere,
        ..link
    };
    let tried = co.unlinkable(&desk.task, &link).map(|why| why.to_string());
    let linked = co.link(&desk.task, &link).refused();
    assert_eq!(tried, Some(linked));
    Ok(())
}

/// A desk whose task names the security auditor, a reviewer, as the author of [`OTHER`], with its typed
/// approve there.
fn mislinked() -> Outcome<Desk> {
    let desk = Desk::open()?;
    let linked = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("security-auditor", linked)?;
    let review = Verdict {
        required: vec![vec!["security-auditor".to_owned()]].into(),
        ..Pr::approve(OTHER, "security-auditor", Some(Scope::Whole))
    };
    desk.write_as("security-auditor", review)?;
    Ok(desk)
}

/// What a task says of [`OTHER`].
trait OnOther {
    /// The positions whose review of it counts at `HEAD`.
    fn reviewed(&self) -> Vec<&str>;
}

impl OnOther for Task {
    fn reviewed(&self) -> Vec<&str> {
        let Ok(reviews) = self
            .turns(&mut NoCarry)
            .reviews(&pull(OTHER), Some(&commit_id(HEAD)));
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
    assert_eq!(task.self_reviewer(&pull(OTHER)), Some("local_developer"));
    desk.write_as("developer", Pr::approve(OTHER, "developer", None))?;
    let task = desk.store().load(&desk.task)?;
    let Ok(own) = task
        .turns(&mut NoCarry)
        .own(&pull(OTHER), Some(&commit_id(HEAD)));
    assert_eq!(own.map(|own| own.role.as_str()), Some("developer"));
    assert_eq!(task.reviewed(), Vec::<&str>::new());
    Ok(())
}

/// The typed review that the author of a PR gives in a position whose review the PR does not need is its self-review:
/// nobody else links the PR as its own. Break: count typed fields as the author's own of a developer alone.
#[test]
fn a_typed_self_review_of_any_position_keeps_the_pr_its_author_s() -> Outcome {
    let desk = Desk::open()?;
    let linked = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("architect", linked)?;
    let review = Verdict {
        required: vec![vec!["security-auditor".to_owned()]].into(),
        ..Pr::approve(OTHER, "architect", Some(Scope::Whole))
    };
    desk.write_as("architect", review)?;
    assert!(desk.store().load(&desk.task)?.self_reviewed(&pull(OTHER)));
    let refused = desk
        .co("developer")
        .link(&desk.task, &Pr::at(OTHER)?)
        .refused();
    assert_eq!(
        refused,
        format!(
            "{OTHER} is already linked to {} by dry-architect, who gave its self-review.",
            desk.task
        )
    );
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
    assert_eq!(
        desk.store().load(&desk.task)?.reviewed(),
        ["security-auditor"]
    );
    Ok(())
}

/// Who takes no PR from the member recorded as its author: a member that reviewed it, the author's peer, a position its
/// paths need a review of, and anybody after the recorded author's self-review. Break: drop one of the four checks.
#[test]
fn a_reviewer_takes_no_pr_and_nobody_a_self_reviewed_one() -> Outcome {
    let desk = Desk::open()?;
    let by = |why: &str| {
        format!(
            "{URL} is already linked to {} by dry-developer, {why}.",
            desk.task
        )
    };
    let reviews = by("and you review it, so you are not its author");
    let peer = desk.co("peer").link(&desk.task, &Pr::at(URL)?).refused();
    assert_eq!(peer, reviews);
    desk.write_as(
        "security-auditor",
        Pr::approve(URL, "security-auditor", Some(Scope::Whole)),
    )?;
    let reviewed = desk
        .co("security-auditor")
        .link(&desk.task, &Pr::at(URL)?)
        .refused();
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
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    desk.write_as("manager", settled)?;
    let merged = desk.co("architect").link(&desk.task, &Pr::at(URL)?);
    assert_eq!(merged.refused(), already(URL));
    Ok(())
}

/// Names: the member who linked a PR links it to the same task again: the store answers that it is linked, and the
/// link writes nothing and looks at that task's log alone. Break: refuse it as already linked, or look at every task.
#[test]
fn a_member_linking_its_own_pr_again_writes_nothing() -> Outcome {
    let desk = Desk::open()?;
    desk.open_task("Another task")?;
    let before = desk.file("events.jsonl");
    let looks = Used::so_far().looks;
    assert_eq!(
        desk.co("developer").may_link(&desk.task, &Pr::of(URL)?)?,
        Linking::Again
    );
    desk.co("developer").link(&desk.task, &Pr::at(URL)?)?;
    assert_eq!(Used::so_far().looks, looks + 1);
    assert_eq!(desk.file("events.jsonl"), before);
    Ok(())
}

/// A closed task takes no link; the manager opens a new one. Break: drop the open check, and the PR links to the
/// closed task.
#[test]
fn a_closed_task_takes_no_link() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("manager", step(Step::Done, "stopped: the review was sent"))?;
    let refusal = desk
        .co("developer")
        .link(&desk.task, &Pr::at(OTHER)?)
        .refused();
    let task = &desk.task;
    assert_eq!(
        refusal,
        format!("{task} is closed; link {OTHER} to an open task; the manager opens one.")
    );
    assert!(!desk.store().load(task)?.prs.contains_key(&pull(OTHER)));
    Ok(())
}

/// A checkout of another branch is not the PR's author's. Break: drop the branch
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
    let refusal = desk
        .co("security-auditor")
        .link(&desk.task, &link)
        .refused();
    assert_eq!(
        refusal,
        format!(
            "only its author links {OTHER}, from the checkout of its branch feature-b; this one is on no branch at \
             aaaaaaa."
        )
    );
    assert!(
        !desk
            .store()
            .load(&desk.task)?
            .prs
            .contains_key(&pull(OTHER))
    );
    Ok(())
}

/// An outside author's PR, whose linker is not its author, links
/// from a detached checkout only at its head commit, and not from a checkout of another branch at that commit. Break:
/// let a detached checkout at any commit link, and the unread or other head links.
#[test]
fn a_detached_checkout_links_an_outside_author_s_pr_only_at_its_head() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::by(OTHER, "someone", "main")?;
    link.pr.head_sha = commit_id(&"2".repeat(40));
    let checkout = |branch: Option<&str>, head: Option<&str>| LinkedFrom {
        branch: branch.map(str::to_owned),
        head: head.map(commit_id),
    };
    for (here, on) in [
        (checkout(None, None), "no branch at an unknown commit"),
        (
            checkout(None, Some(&"1".repeat(40))),
            "no branch at 1111111",
        ),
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
    assert_eq!(
        task.outside.get(&pull(OTHER)).map(String::as_str),
        Some("someone")
    );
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
    assert!(
        !desk
            .co("developer")
            .link(&routed, &Pr::at(elsewhere)?)?
            .routed
    );
    Ok(())
}

/// An open task keeps its PR. Break: look the PR up in the
/// linking task alone, and the peer links PR 9 to the later task too.
#[test]
fn a_pr_an_open_task_links_cannot_link_to_another() -> Outcome {
    let desk = Desk::open()?;
    let later = desk.later_task()?;
    let refusal = desk.co("peer").link(&later, &Pr::at(URL)?).refused();
    assert_eq!(
        refusal,
        format!("{URL} is already linked to {}.", desk.task)
    );
    Ok(())
}

/// Once its task closes, a PR links to a new one,
/// which then owns it. Break: refuse a PR any task links, and the later task's link is refused.
#[test]
fn a_closed_tasks_pr_links_to_a_new_task_which_then_owns_it() -> Outcome {
    let desk = Desk::open()?;
    let later = desk.later_task()?;
    desk.write_as("manager", step(Step::Done, "stopped: the review was sent"))?;
    desk.co("peer").link(&later, &Pr::at(URL)?)?;
    let listing = desk.store().tasks()?;
    let owner = listing.task_of(&subject(URL)).map(|task| task.id.as_str());
    assert_eq!(
        owner,
        Some(later.as_str()),
        "the open task owns the PR, not the closed one"
    );
    Ok(())
}

/// Breaks: give a new reason to the open task alone, and the owner reads the old one of the closed task; or take a hand-up
/// back there alone, and the closed one that holds it keeps the merge the owner's.
#[test]
fn a_hand_up_in_a_task_that_closed_since_is_changed_and_taken_back_too() -> Outcome {
    let desk = Desk::open()?;
    let pr: PullRequestRef = URL.parse()?;
    let why = "it decides how names work".parse::<OneLine>()?;
    assert!(desk.co("manager").hands_up(&pr, Some(why))?);
    let later = desk.later_task()?;
    desk.write_as("manager", step(Step::Done, "stopped: the review was sent"))?;
    desk.co("peer").link(&later, &Pr::at(URL)?)?;
    let is_asked = || -> Outcome<bool> {
        Ok(desk
            .store()
            .tasks()?
            .iter()
            .any(|task| task.asks_owner(&pr)))
    };
    assert!(is_asked()?);
    let newer = "it decides who may merge";
    let why = || newer.parse::<OneLine>();
    assert!(desk.co("manager").hands_up(&pr, Some(why()?))?);
    let listing = desk.store().tasks()?;
    let reasons: Vec<_> = listing
        .iter()
        .filter_map(|task| task.request(&pr))
        .map(|request| request.handed())
        .collect();
    assert_eq!(reasons, [Some(newer); 2]);
    assert!(!desk.co("manager").hands_up(&pr, Some(why()?))?);
    assert!(desk.co("manager").hands_up(&pr, None)?);
    assert!(!is_asked()?);
    assert!(!desk.co("manager").hands_up(&pr, None)?);
    Ok(())
}

/// The operator rel opened the release, so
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
    desk.hire("team-lead", "team-lead", "claude")?;
    let url = format!("https://github.com/{RELEASED}/pull/82");
    let files = ["deploy/api.yaml", "Cargo.lock"];
    let release = Pr::on(&url, "release", &files)?;
    let refusal = desk.co("rel").link(&desk.task, &release).refused();
    let asked = format!(
        "{url} needs release-operator review, and rel is the only release-operator, who does not review its own: hire \
         a second one, or let another member open the PR and link it, and review it yourself."
    );
    assert_eq!(refusal, asked);
    desk.co("developer").link(&desk.task, &release)?;
    let config = Config::load(&Build::compiled())?;
    let required =
        config.required(&Pr::of(&url)?.repo, &release.files, GateName::Merge, &[]);
    assert!(
        required.contains(&vec!["release-operator".to_owned()]),
        "{required:?}"
    );
    Ok(())
}

/// An outside author's PR has no
/// self-review, so its linker's review counts; its login is recorded. Break: run the only-reviewer check on an outside
/// PR, and the architect's link is refused.
#[test]
fn the_only_staffed_architect_links_an_outside_authors_pr_on_a_design_path() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("architect", "architect", "claude")?;
    let mut link = Pr::by(OTHER, "someone", "main")?;
    link.files = vec!["build/roles.toml".to_owned()];
    let task = desk.co("architect").link(&desk.task, &link)?.task;
    assert_eq!(
        task.outside.get(&pull(OTHER)).map(String::as_str),
        Some("someone")
    );
    Ok(())
}

/// A reviewer holds the developer position too,
/// so a second holder leaves a developer's PR reviewable. Break: match the reviewer's role as is, and the link stays
/// refused after rev-9's hire.
#[test]
fn a_second_staffed_holder_of_the_position_lets_the_link_through() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("developer", "developer", "claude")?;
    desk.hire("team-lead", "team-lead", "claude")?;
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
         stacked there: open it from main; while another PR lands before it, it stays a draft (gh pr ready --undo \
         {SECOND})."
    );
    assert_eq!(refusal, asked);
    link.pr.base = "main".to_owned();
    let task = desk.co("developer").link(&desk.task, &link)?.task;
    assert!(task.prs.contains_key(&pull(SECOND)));
    Ok(())
}

/// The owner's and an outside author's accounts move their own bases. Break: drop the opener-login check, and the
/// owner's stacked PR is refused.
#[test]
fn the_owners_and_an_outside_authors_stacked_prs_link_where_only_the_owners_account_moves_a_base()
-> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    for (number, author) in [(10, OWNER_LOGIN), (11, "someone")] {
        let url = format!("https://github.com/{SECOND_REPO}/pull/{number}");
        let task = desk
            .co("developer")
            .link(&desk.task, &Pr::by(&url, author, "t1-base")?)?
            .task;
        assert!(task.prs.contains_key(&pull(&url)), "{author}");
    }
    Ok(())
}

/// In the company's repo the App moves its own bases.
/// Break: refuse every stacked PR, and this one is refused.
#[test]
fn a_stacked_pr_links_where_its_author_moves_the_base() -> Outcome {
    let desk = Desk::open()?;
    let mut link = Pr::at(OTHER)?;
    link.pr.base = "t1-base".to_owned();
    link.default = Some("main".to_owned());
    let task = desk.co("developer").link(&desk.task, &link)?.task;
    assert!(task.prs.contains_key(&pull(OTHER)));
    Ok(())
}

/// A tag only its authors position could review is refused and an untag takes its groups back.
/// `link` refused this through a path, and `tag` let it through. A tag joins its groups to the ones a verdict
/// recorded, and an untag takes them back. Break: drop the only-reviewer check from `tag`, and the design tag goes
/// through.
#[test]
fn a_tag_only_its_authors_position_could_review_is_refused_and_an_untag_takes_its_groups_back()
-> Outcome {
    let desk = Desk::open()?;
    desk.hire("architect", "architect", "claude")?;
    desk.hire("team-lead", "team-lead", "claude")?;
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
    let required = task.required_at(
        &subject(OTHER),
        &task.thread(&subject(OTHER)),
        Some(&commit_id(HEAD)),
    );
    assert!(
        required.is_empty(),
        "no write recorded the PR's groups: {required:?}"
    );
    let review = Verdict {
        subject: subject(OTHER).into(),
        required: vec![vec!["developer".to_owned()]].into(),
        ..verdict_of("architect", Decision::Approve)
    };
    desk.write_as("architect", review)?;
    let task = desk.store().load(&desk.task)?;
    let required = task.required_at(
        &subject(OTHER),
        &task.thread(&subject(OTHER)),
        Some(&commit_id(HEAD)),
    );
    let groups = |names: &[&str]| -> Vec<Vec<String>> {
        names.iter().map(|name| vec![(*name).to_owned()]).collect()
    };
    assert_eq!(required, groups(&["developer", "security-auditor"]));
    let refusal = desk
        .co("team-lead")
        .untag(&other, "performance", None)
        .refused();
    assert_eq!(
        refusal,
        format!("{OTHER} carries no tag 'performance'; its tags: security.")
    );
    let task = desk.co("team-lead").untag(&other, "security", None)?;
    let required = task.required_at(
        &subject(OTHER),
        &task.thread(&subject(OTHER)),
        Some(&commit_id(HEAD)),
    );
    assert_eq!(
        task.tags.get(&pull(OTHER)).cloned().unwrap_or_default(),
        Vec::<String>::new()
    );
    assert_eq!(required, groups(&["developer"]));
    let refusal = desk
        .co("team-lead")
        .untag(&other, "security", None)
        .refused();
    assert_eq!(
        refusal,
        format!("{OTHER} carries no tag 'security'; its tags: none.")
    );
    Ok(())
}

/// The manager tags a PR where the company has no team lead. Break: ask `taggable` for the team lead in every company.
#[test]
fn the_manager_tags_a_pr_of_a_company_without_a_team_lead() -> Outcome {
    let desk = Desk::open()?.without_a_lead();
    let pr = Pr::of(URL)?;
    let refusal = desk.co("developer").tag(&pr, "security").refused();
    assert!(refusal.starts_with("this belongs to manager"), "{refusal}");
    let task = desk.co("manager").tag(&pr, "security")?;
    assert_eq!(
        task.tags.get(&pull(URL)).cloned(),
        Some(vec!["security".to_owned()])
    );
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
    assert!(
        refusal.starts_with("this belongs to team-lead"),
        "{refusal}"
    );
    let refusal = desk
        .co("team-lead")
        .tag(&Pr::of(STRAY)?, "security")
        .refused();
    assert_eq!(
        refusal,
        format!("{STRAY} is no open PR of an open task; link it first.")
    );
    let events = desk.co("team-lead").tag(&pr, "security")?.events.len();
    let task = desk.co("team-lead").tag(&pr, "security")?;
    assert_eq!(
        (task.events.len(), task.tags.get(&pull(URL)).cloned()),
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

/// Breaks: record no author of its own, and a member's review counts as the author's; write a link twice; take a request
/// that a member linked.
#[test]
fn the_daemons_own_request_has_no_member_as_its_author() -> Outcome {
    let desk = Desk::open()?;
    let head = "| row | owner | files | state |\n|---|---|---|---|\n";
    fs::write(
        desk.path("plan.md"),
        format!("{head}| A. work | free | a.rs | open |\n"),
    )?;
    let mut daemon = desk.co("developer");
    daemon.session = Session {
        id: WATCHER.to_owned(),
        claude: None,
    };
    let row =
        |row: &str| -> Outcome<Subtask> { Ok(format!("{}/{row}", desk.task).parse()?) };
    let unknown = daemon.link_own(&row("B")?, &pull(OTHER)).refused();
    assert_eq!(unknown, format!("{} has no open row B.", desk.task));

    daemon.link_own(&row("A")?, &pull(OTHER))?;
    let events = desk.store().load(&desk.task)?.events.len();
    daemon.link_own(&row("A")?, &pull(OTHER))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.events.len(), events, "linked once");
    assert_eq!(
        task.prs.get(&pull(OTHER)).map(String::as_str),
        Some(WATCHER)
    );
    assert_eq!(task.self_reviewer(&pull(OTHER)), None);
    assert_eq!(task.rows_of(&pull(OTHER), Of::Any), ["A"]);
    let lead = task.lead(&nobody());
    assert!(lead.is_some());
    assert_eq!(
        task.developer(&pull(OTHER), &nobody()),
        lead,
        "who fixes it"
    );

    let link = Pr::on(STRAY, "feature", &[])?;
    desk.co("developer").link(&desk.task, &link)?;
    let taken = daemon.link_own(&row("A")?, &pull(STRAY)).refused();
    assert!(taken.contains("is already linked to"), "{taken}");
    Ok(())
}

/// Breaks: leave the row untaken or give one another member took, let a refused take end the link, take the first of
/// several rows, leave the row a link named before, write a row twice, take a row the plan has not, take it before the
/// link stands, or keep the row of a link that moved to another member.
#[test]
fn a_request_names_the_only_open_row_of_its_author_or_the_one_given() -> Outcome {
    let desk = Desk::open()?;
    let task: TaskId = desk.task.parse()?;
    let name = desk.store().load(&desk.task)?.names["local_developer"].clone();
    let plan = |rows: &[(&str, &str)]| -> Outcome {
        let head = "| row | owner | files | state |\n|---|---|---|---|\n".to_owned();
        let rows = rows
            .iter()
            .map(|(id, state)| format!("| {id}. work | {name} | a.rs | {state} |\n"));
        Ok(fs::write(
            desk.path("plan.md"),
            head + &rows.collect::<String>(),
        )?)
    };
    let link = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("developer", link)?;
    let beside =
        |named: Option<&str>, beside: &[String]| -> Result<RowOfPr, CompanyError> {
            let mut co = desk.co("developer");
            let named = named.map(|named| {
                Ok::<_, CompanyError>(co.open_row(&task, named)?.beside(beside))
            });
            let named = named.transpose()?;
            co.row_of(&task, &pull(OTHER), named)
        };
    let row = |named: Option<&str>| beside(named, &[]);
    plan(&[("A", "done")])?;
    assert_alike!(row(None)?, RowOfPr::NoRow);
    plan(&[("A", "open"), ("B", "open")])?;
    assert_alike!(row(None)?, RowOfPr::OneOf(vec!["A".into(), "B".into()]));
    assert_eq!(
        row(Some("C")).refused(),
        format!("{task} has no open row C; its open rows: A, B.")
    );
    plan(&[("A", "open"), ("B", "done")])?;
    assert_alike!(row(None)?, RowOfPr::Named(vec!["A".into()]));
    let events = desk.store().load(&desk.task)?.events.len();
    assert_alike!(row(None)?, RowOfPr::Named(vec!["A".into()]));
    assert_eq!(
        desk.store().load(&desk.task)?.events.len(),
        events,
        "said once"
    );
    plan(&[("A", "open"), ("B", "open")])?;
    assert_alike!(
        row(Some("B"))?,
        RowOfPr::Named(vec!["B".into()]),
        "in place of A"
    );
    assert_alike!(row(Some("A"))?, RowOfPr::Named(vec!["A".into()]));
    let rows = ["A".to_owned(), "B".to_owned()];
    let both = RowOfPr::Named(rows.to_vec());
    assert_alike!(beside(Some("B"), &rows)?, both);
    assert_alike!(row(None)?, both);
    let pr = pull(OTHER);
    let line = RowLine {
        task: &task,
        change: &pr.name(),
        row: &both,
    };
    assert_eq!(line.to_string(), format!("{pr} is for rows A, B.\n"));
    desk.hire("developer", "developer", "claude")?;
    plan(&[("A", "open"), ("B", "open")])?;
    let before = desk.file("plan.md");
    desk.co("developer").open_row(&task, "A")?;
    assert_eq!(
        desk.co("stranger").open_row(&task, "A").refused(),
        format!("you are not in {task}; take the row first: `co take {task} A`.")
    );
    assert_eq!(
        desk.file("plan.md"),
        before,
        "a link that is refused after this leaves the row"
    );
    let begun = beside(Some("A"), &rows)?;
    let RowOfPr::Taken(taken) = &begun else {
        panic!("{begun:?}");
    };
    assert_eq!(taken.row.id(), "A");
    let line = RowLine {
        task: &task,
        change: &pr.name(),
        row: &begun,
    };
    assert_eq!(
        line.to_string(),
        format!("{pr} is for row A, which is yours now.\nIt is for B too.\n")
    );
    let took =
        |id: &str| format!("| {id}. work | {name} (took; was {name}) | a.rs | open |");
    assert!(
        desk.file("plan.md").contains(&took("A")),
        "{}",
        desk.file("plan.md")
    );
    assert_alike!(beside(Some("A"), &rows)?, both, "taken once");
    let later = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_as("developer", later)?;
    plan(&[("A", "done"), ("B", "open")])?;
    let only = desk.co("developer").row_of(&task, &pull(URL), None)?;
    assert!(
        matches!(&only, RowOfPr::Taken(taken) if taken.row.id() == "B"),
        "{only:?}"
    );
    assert!(
        desk.file("plan.md").contains(&took("B")),
        "{}",
        desk.file("plan.md")
    );
    let others = desk.file("plan.md").replace(
        &format!("{name} (took; was {name})"),
        "dev-7 (took; was free (developer))",
    );
    fs::write(desk.path("plan.md"), others)?;
    assert_eq!(
        row(Some("B")).refused(),
        format!("row B of {task} is dev-7's, who took it.")
    );
    plan(&[("A", "held (the owner's word)"), ("B", "done")])?;
    let held = row(Some("A"))?;
    assert!(
        matches!(&held, RowOfPr::Untaken(row, why) if row == "A" && why.reason().contains("held")),
        "{held:?}"
    );
    let auditors = "| row | owner | files | state |\n|---|---|---|---|\n| A. work | free (security-auditor) | a.rs | open |\n";
    fs::write(desk.path("plan.md"), auditors)?;
    let another = row(Some("A"))?;
    assert!(
        matches!(&another, RowOfPr::Untaken(row, why) if row == "A" && why.reason().contains("not free")),
        "{another:?}"
    );
    desk.write_as(
        "manager",
        Paused {
            word: "W-0001".parse()?,
        },
    )?;
    plan(&[("A", "done"), ("B", "open")])?;
    let paused = row(Some("B"))?;
    assert!(
        matches!(&paused, RowOfPr::Untaken(row, why) if row == "B" && why.reason().contains("paused")),
        "{paused:?}"
    );
    assert_eq!(
        desk.store()
            .load(&desk.task)?
            .rows_of(&pull(OTHER), Of::Any),
        ["B"]
    );
    let plan_now = desk.file("plan.md");
    assert!(!plan_now.contains("(took"), "{plan_now}");
    let other = desk
        .co("security-auditor")
        .row_of(&task, &pull(OTHER), None);
    assert_eq!(
        other.refused(),
        format!("{task} links no {} of yours.", pull(OTHER))
    );
    let moved = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("security-auditor", moved)?;
    let moved = desk.store().load(&desk.task)?;
    assert!(
        moved.rows_of(&pull(OTHER), Of::Any).is_empty(),
        "its new author's row is another"
    );
    let request = moved.request(&pull(OTHER)).ok_or("no request")?;
    assert_eq!(request.last_rows(), ["B"]);
    Ok(())
}

/// Linked again for a row that goes on, a request would merge with the held row's work in it. Breaks: let the link drop
/// the held row, or forget it once another member links the request, also where it names both; or refuse one that keeps it, or that drops a row the
/// stop leaves out.
#[test]
fn a_link_drops_no_row_that_the_stop_holds() -> Outcome {
    let desk = Desk::open()?;
    let task: TaskId = desk.task.parse()?;
    let name = desk.store().load(&desk.task)?.names["local_developer"].clone();
    let rows = ["A", "B"].map(|id| format!("| {id}. work | {name} | a.rs | open |\n"));
    let plan = format!(
        "| row | owner | files | state |\n|---|---|---|---|\n{}",
        rows.concat()
    );
    fs::write(desk.path("plan.md"), plan)?;
    let link = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("developer", link)?;
    let linked =
        |role: &str, named: &str, beside: &[&str]| -> Result<RowOfPr, CompanyError> {
            let mut co = desk.co(role);
            let beside: Vec<String> = beside.iter().map(ToString::to_string).collect();
            let named = co.open_row(&task, named)?.beside(&beside);
            co.row_of(&task, &pull(OTHER), Some(named))
        };
    linked("developer", "A", &[])?;
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop all but B".to_owned(),
        except: [format!("{task}/B")].into(),
    })?;
    let refused = linked("developer", "B", &[]).refused();
    let says = format!(
        "{} stays for row A of {task}, since all work is held by",
        pull(OTHER)
    );
    assert!(refused.starts_with(&says), "{refused}");
    assert_alike!(
        linked("developer", "B", &["A"])?,
        RowOfPr::Named(vec!["A".into(), "B".into()])
    );
    assert_alike!(
        linked("developer", "A", &[])?,
        RowOfPr::Named(vec!["A".into()]),
        "row B goes on"
    );
    let moved = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("security-auditor", moved)?;
    let refused = linked("security-auditor", "B", &[]).refused();
    assert!(refused.starts_with(&says), "{refused}");
    assert_alike!(
        linked("security-auditor", "B", &["A"])?,
        RowOfPr::Named(vec!["A".into(), "B".into()]),
        "row A stays, though only B is written yet"
    );
    Ok(())
}

/// Breaks: bring no row for a branch without a request; take one of several; let a member who neither leads the task nor goes on
/// with the request name another's row; refuse a team lead that; or let the author's next link drop what was joined.
#[test]
fn a_joined_change_brings_its_row_and_the_author_s_link_keeps_it() -> Outcome {
    let desk = Desk::open()?;
    let took = |name: &str| format!("{name} (took; was free (developer))");
    let (author, joiner) = (took("dry-developer"), took("dry-team-lead"));
    let (a, b, c) = (
        ("A", author.as_str(), "", "open"),
        ("B", joiner.as_str(), "", "open"),
        ("C", joiner.as_str(), "", "open"),
    );
    desk.plan(&[a, b])?;
    let of_task = |rows: &[&str]| JoinedRows {
        task: desk.task.clone(),
        rows: rows.iter().map(ToString::to_string).collect(),
    };
    let into = pull(URL);
    let rows =
        desk.co("team-lead")
            .rows_to_join(&into, &[], JoinInto::Open { at: None })?;
    let rows: Vec<JoinedRows> = rows.into_iter().collect();
    assert_eq!(rows, [of_task(&["B"])]);
    let theirs = ["A".to_owned()];
    let why = desk.co("security-auditor").rows_to_join(
        &into,
        &theirs,
        JoinInto::Open { at: None },
    );
    assert!(why.is_err_and(|why| why.to_string().contains("A is no open row of yours")));
    assert_eq!(
        desk.co("team-lead")
            .rows_to_join(&into, &theirs, JoinInto::Open { at: None })?,
        Some(of_task(&["A"]))
    );
    assert_eq!(
        desk.co("team-lead")
            .rows_go_along(&rows, (&into, PrState::Open))?,
        ["B"]
    );

    let task: TaskId = desk.task.parse()?;
    let mut co = desk.co("developer");
    let named = co.open_row(&task, "A")?;
    co.row_of(&task, &into, Some(named))?;
    let mut kept = desk
        .store()
        .load(&desk.task)?
        .rows_of(&into, Of::Any)
        .to_vec();
    kept.sort();
    assert_eq!(kept, ["A", "B"]);

    desk.plan(&[a, b, c])?;
    let why = desk
        .co("team-lead")
        .rows_to_join(&into, &[], JoinInto::Open { at: None });
    assert!(why.is_err_and(|why| why.to_string().ends_with("of B, C")));
    let both = ["B".to_owned(), "C".to_owned()];
    assert_eq!(
        desk.co("team-lead")
            .rows_to_join(&into, &both, JoinInto::Open { at: None })?,
        Some(of_task(&["B", "C"]))
    );
    Ok(())
}

/// Breaks: drop the rows of the others, or that of whoever linked it before, once one more of a joint request links it; or
/// keep the row of a wrong link that is replaced.
#[test]
fn a_joint_request_keeps_each_member_s_row_whoever_links_it() -> Outcome {
    let desk = Desk::open()?;
    let of = |id: &'static str, role: &str| {
        (id, format!("dry-{role} (took; was free (developer))"))
    };
    let rows = [
        of("A", "developer"),
        of("B", "team-lead"),
        of("C", "security-auditor"),
    ];
    let rows: Vec<(&str, &str, &str, &str)> = rows
        .iter()
        .map(|(id, owner)| (*id, owner.as_str(), "", "open"))
        .collect();
    desk.plan(&rows)?;
    let task: TaskId = desk.task.parse()?;
    let links = |role: &str, url: &str, row: &str| -> Outcome<Vec<String>> {
        let link = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        desk.write_as(role, link)?;
        let mut co = desk.co(role);
        let named = co.open_row(&task, row)?;
        co.row_of(&task, &pull(url), Some(named))?;
        let task = desk.store().load(&desk.task)?;
        let mut rows = task.rows_of(&pull(url), Of::Any).to_vec();
        rows.sort();
        Ok(rows)
    };
    assert_eq!(links("security-auditor", OTHER, "C")?, ["C"]);
    assert_eq!(links("developer", OTHER, "A")?, ["A"], "C was a wrong link");

    let joint = pull(URL);
    let rows =
        desk.co("team-lead")
            .rows_to_join(&joint, &[], JoinInto::Open { at: None })?;
    let rows: Vec<JoinedRows> = rows.into_iter().collect();
    desk.co("team-lead")
        .rows_go_along(&rows, (&joint, PrState::Open))?;
    assert_eq!(links("developer", URL, "A")?, ["A", "B"]);
    for (role, row) in [("security-auditor", "C"), ("developer", "A")] {
        assert_eq!(links(role, URL, row)?, ["A", "B", "C"], "{role}");
    }
    Ok(())
}

/// Breaks: ask for an open row; take a request that is not merged; write the rows or the repair twice; drop the row that
/// the request had.
#[test]
fn a_repair_is_for_the_rows_of_the_merged_request_that_ended_too() -> Outcome {
    let desk = Desk::open()?;
    let task: TaskId = desk.task.parse()?;
    let plan = "| row | owner | files | state |\n|---|---|---|---|\n| A. work | dev-7 | a.rs | done |\n";
    fs::write(desk.path("plan.md"), plan)?;
    let link = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("peer", link)?;
    let mended = || desk.co("developer").mended(&task, &pull(OTHER));
    assert!(mended().refused().contains("is not merged"));
    let settled = PrSettled {
        url: pull(OTHER).into(),
        state: PrState::Merged,
    };
    desk.write_as("manager", settled)?;
    assert!(mended().refused().contains("is for no row"));
    let named = PrRow {
        url: pull(OTHER).into(),
        row: "A".into(),
        beside: Vec::new(),
    };
    desk.write_as("peer", named)?;
    let merged = mended()?;
    assert_eq!(
        (merged.rows.as_slice(), merged.author.as_str()),
        (["A".to_owned()].as_slice(), "local_peer")
    );
    assert!(
        desk.co("peer")
            .mends(&task, &pull(URL), &merged)
            .refused()
            .contains("links no"),
        "another member linked it"
    );

    let own = PrRow {
        url: pull(URL).into(),
        row: "B".into(),
        beside: Vec::new(),
    };
    desk.write_as("developer", own)?;
    desk.co("developer").mends(&task, &pull(URL), &merged)?;
    let after = desk.store().load(&desk.task)?;
    assert_eq!(after.rows_of(&pull(URL), Of::Any), ["B", "A"]);
    let repair = RequestKind::Work {
        mends: Some(pull(OTHER).into()),
    };
    let request = after.request(&pull(URL)).ok_or("no request")?;
    assert_eq!(*request.kind(), repair);
    desk.co("developer").mends(&task, &pull(URL), &merged)?;
    assert_eq!(
        desk.store().load(&desk.task)?.events.len(),
        after.events.len()
    );
    Ok(())
}

/// The commit that `feature` left `main` at.
const LEFT: &str = BASE_TIP;

/// The push of the branch `feature`.
fn feature() -> PushRef {
    PushRef {
        repo: REPO.parse().expect("a repository"),
        branch: "feature".to_owned(),
    }
}

/// A push of `feature` at [`HEAD`], shown from [`LEFT`] and let go, with the verdict of its author and what `given`
/// says there: each a position and its decision.
fn let_go(given: &[(&str, Decision)]) -> Outcome<Desk> {
    let desk = Desk::open()?;
    let push = feature();
    for (role, decision) in [("developer", Decision::Approve)].iter().chain(given) {
        let verdict = Verdict {
            subject: Subject::Push(push.clone()).into(),
            base_sha: None,
            ..verdict_of(role, *decision)
        };
        desk.write_as(role, verdict)?;
    }
    desk.co("manager")
        .push_let_go(&push, &commit_id(HEAD), &commit_id(LEFT))?;
    Ok(desk)
}

/// GitHub where a branch at [`HEAD`] left `main` at `fork`, and `main` changed `since` after [`LEFT`].
fn github(fork: &str, since: &[&str]) -> FakeGitHub {
    let mut github = FakeGitHub::new();
    let compare = |merge_base: &str, files: &[&str]| Compare {
        files: files
            .iter()
            .map(|file| FileDiff {
                filename: (*file).to_owned(),
                status: "modified".to_owned(),
                previous_filename: None,
                blob: None,
                patch: None,
                changes: 1,
            })
            .collect(),
        merge_base: merge_base.to_owned(),
    };
    let pair = |base: &str, head: &str| (base.to_owned(), head.to_owned());
    github
        .compares
        .insert(pair("main", HEAD), compare(fork, &[]));
    github
        .compares
        .insert(pair(LEFT, "main"), compare(LEFT, since));
    github
}

impl Desk {
    /// The task once its developer linked `link` as `co pr link` does, with what `github` tells of its push.
    fn linked_after(&self, link: Link, github: &FakeGitHub) -> Outcome<Task> {
        let mut co = self.co("developer");
        let pushed = co.read_on_push(github, &self.task, &link.pr, &link.files)?;
        Ok(co.link(&self.task, &Link { pushed, ..link })?.task)
    }
}

/// The file the push changes.
const WORKFLOW: &str = ".github/workflows/ci.yml";

/// Breaks: leave the push's verdicts off the request; count its author's as the request's self-review; or carry them to
/// a commit nobody read on the push.
#[test]
fn a_push_s_reviews_count_on_the_request_of_its_branch_at_that_commit() -> Outcome {
    let desk = let_go(&[
        ("security-auditor", Decision::Approve),
        ("team-lead", Decision::Approve),
    ])?;
    let link = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    let task = desk.linked_after(link, &github(LEFT, &["src/lib.rs"]))?;
    assert_eq!(task.reviewed(), ["security-auditor", "team-lead"]);
    assert!(!task.self_reviewed(&pull(OTHER)));
    let next = commit_id(&"c".repeat(40));
    let Ok(later) = task.turns(&mut NoCarry).reviews(&pull(OTHER), Some(&next));
    assert!(later.is_empty(), "{later:?}");
    let thread = task.thread(&subject(OTHER));
    let heading = task.heading(thread.last().ok_or("a verdict")?);
    assert!(
        heading.ends_with(&format!("given on push:{REPO}@feature")),
        "{heading}"
    );
    Ok(())
}

/// Breaks: go by the groups that a verdict records, of which one on a push has none, and the request lacks an approve
/// though all were given; take the push's approves for all that its files need; or take a list cut short for all of them.
#[test]
fn a_request_lacks_the_reviews_alone_that_its_push_had_not() -> Outcome {
    let mut github = github(LEFT, &[]);
    github
        .files
        .insert(OTHER.to_owned(), vec![WORKFLOW.to_owned()]);
    let lacks = |github: &FakeGitHub, given: &[&str]| -> Outcome<Option<String>> {
        let given: Vec<_> = given
            .iter()
            .map(|role| (*role, Decision::Approve))
            .collect();
        let desk = let_go(&given)?;
        let peer = Verdict {
            subject: Subject::Push(feature()).into(),
            base_sha: None,
            ..verdict_of("developer", Decision::Approve)
        };
        desk.write_as("peer", peer)?;
        desk.linked_after(Pr::on(OTHER, "feature", &[WORKFLOW])?, github)?;
        let mut co = desk.co("team-lead");
        Ok(co.lacks_at(github, &pull(OTHER), &commit_id(HEAD))?)
    };
    assert_eq!(lacks(&github, &["security-auditor", "team-lead"])?, None);
    assert_eq!(
        lacks(&github, &["team-lead"])?.as_deref(),
        Some("no approval of its newest version by security-auditor")
    );

    // GitHub lists no more than so many files, and the auditor's may be one that it left out.
    let many = (0..3001).map(|n| format!("src/{n}.rs")).collect();
    github.files.insert(OTHER.to_owned(), many);
    let unknown = lacks(&github, &["team-lead"])?;
    assert!(unknown.is_some(), "its files are not all known");
    Ok(())
}

/// Break: ask the request's own task alone for who wrote a part, and a verdict on the push stands though its giver took a row
/// of another task that went into the request.
#[test]
fn a_push_s_verdict_goes_once_its_member_s_row_of_another_task_went_in() -> Outcome {
    let desk = let_go(&[("team-lead", Decision::Approve)])?;
    let link = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    desk.linked_after(link, &github(LEFT, &[]))?;
    let verdicts = || -> Outcome<usize> {
        let listing = desk.store().tasks()?;
        let task = listing.tasks.iter().find(|task| task.id == desk.task);
        let task = task.ok_or("the request's task")?;
        Ok(task.thread(&subject(OTHER)).len())
    };
    assert_eq!(verdicts()?, 1, "before the row went in");

    let beside = desk.staffed_beside()?;
    let taken = Taken {
        role: "team-lead".to_owned(),
        member: member("team-lead").id,
        name: "dry-team-lead".to_owned(),
        row: "Roof".to_owned(),
        repos: vec![REPO.to_owned()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    let joined = PrJoined {
        url: pull(OTHER).into(),
        rows: vec!["Roof".to_owned()],
    };
    desk.write_to(&beside, "team-lead", taken)?;
    desk.write_to(&beside, "team-lead", joined)?;
    assert_eq!(verdicts()?, 0);
    Ok(())
}

/// Break: add the push's verdicts anew with each link, and the thread holds one twice once the author takes the request
/// from who linked it wrongly.
#[test]
fn a_push_s_verdict_stands_once_on_a_request_linked_twice() -> Outcome {
    let desk = let_go(&[("team-lead", Decision::Approve)])?;
    let link = || Pr::on(OTHER, "feature", &[WORKFLOW]);
    let github = github(LEFT, &[]);
    let pushed = desk.co("developer").read_on_push(
        &github,
        &desk.task,
        &link()?.pr,
        &link()?.files,
    )?;
    let first = Link { pushed, ..link()? };
    desk.co("security-auditor").link(&desk.task, &first)?;
    let task = desk.linked_after(link()?, &github)?;
    assert_eq!(task.self_reviewer(&pull(OTHER)), Some("local_developer"));
    assert_eq!(task.thread(&subject(OTHER)).len(), 1);
    Ok(())
}

/// Break: put the push's verdicts behind those that the request has, and an older approve ends a newer `changes`.
#[test]
fn a_push_s_verdict_stands_before_a_later_one_on_the_request() -> Outcome {
    let desk = let_go(&[("team-lead", Decision::Approve)])?;
    let mislinked = PrLinked {
        url: pull(OTHER).into(),
        author: String::new(),
    };
    desk.write_as("security-auditor", mislinked)?;
    let later = Verdict {
        subject: subject(OTHER).into(),
        ..verdict_of("team-lead", Decision::Changes)
    };
    desk.write_as("team-lead", later)?;
    let link = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    let task = desk.linked_after(link, &github(LEFT, &[]))?;
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(OTHER), Some(&commit_id(HEAD)), None);
    assert_eq!(objectors.len(), 1);
    Ok(())
}

/// Break: count its approves alone, and the request goes past what a reviewer asked to change.
#[test]
fn a_changes_on_the_push_stands_on_the_request() -> Outcome {
    let desk = let_go(&[("team-lead", Decision::Changes)])?;
    let link = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    let task = desk.linked_after(link, &github(LEFT, &[]))?;
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(OTHER), Some(&commit_id(HEAD)), None);
    assert_eq!(objectors.len(), 1);
    Ok(())
}

/// Break: let go of what a reviewer asked to change at an earlier commit of the push, which nobody answered.
#[test]
fn a_push_with_an_open_changes_at_an_earlier_commit_counts_on_nothing() -> Outcome {
    let desk = let_go(&[("team-lead", Decision::Approve)])?;
    let read = |desk: &Desk| -> Outcome<bool> {
        let link = Pr::on(OTHER, "feature", &[WORKFLOW])?;
        let github = github(LEFT, &[]);
        let co = desk.co("developer");
        let pushed = co.read_on_push(&github, &desk.task, &link.pr, &link.files)?;
        Ok(pushed.is_some())
    };
    let on_push = |decision, sha: &str| Verdict {
        subject: Subject::Push(feature()).into(),
        sha: Some(commit_id(sha)),
        base_sha: None,
        ..verdict_of("security-auditor", decision)
    };
    let earlier = "c".repeat(40);
    desk.write_as("security-auditor", on_push(Decision::Changes, &earlier))?;
    assert!(!read(&desk)?, "its reviewer answered it at no later commit");
    desk.write_as("security-auditor", on_push(Decision::Approve, HEAD))?;
    assert!(read(&desk)?, "the reviewer approved since");
    Ok(())
}

/// Break: count a verdict on an earlier push of the branch at the commit of a later one, which its reviewer never read.
#[test]
fn a_verdict_on_an_earlier_push_does_not_count_at_a_later_one() -> Outcome {
    let desk = let_go(&[("security-auditor", Decision::Approve)])?;
    let first = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    let mut github = github(LEFT, &[]);
    let mut co = desk.co("architect");
    let pushed = co.read_on_push(&github, &desk.task, &first.pr, &first.files)?;
    co.link(&desk.task, &Link { pushed, ..first })?;
    let next = "c".repeat(40);
    let verdict = Verdict {
        subject: Subject::Push(feature()).into(),
        sha: Some(commit_id(&next)),
        base_sha: None,
        ..verdict_of("team-lead", Decision::Approve)
    };
    desk.write_as("team-lead", verdict)?;
    desk.co("manager")
        .push_let_go(&feature(), &commit_id(&next), &commit_id(LEFT))?;
    let fork = github.compares[&("main".to_owned(), HEAD.to_owned())].clone();
    github
        .compares
        .insert(("main".to_owned(), next.clone()), fork);
    let mut second = Pr::on(OTHER, "feature", &[WORKFLOW])?;
    second.pr.head_sha = commit_id(&next);
    let task = desk.linked_after(second, &github)?;
    let Ok(reviews) = task
        .turns(&mut NoCarry)
        .reviews(&pull(OTHER), Some(&commit_id(&next)));
    assert_eq!(reviews.into_keys().collect::<Vec<_>>(), ["team-lead"]);
    Ok(())
}

/// Breaks: drop the look at the branch, the commit, the commit the change was shown from, the files `main` changed
/// since, or who opened the request.
#[test]
fn a_push_s_reviews_count_on_no_other_change() -> Outcome {
    let same = || Pr::on(OTHER, "feature", &[WORKFLOW]);
    let mut moved = same()?;
    moved.pr.head_sha = commit_id(&"c".repeat(40));
    let cases = [
        (
            "another branch",
            Pr::on(OTHER, "other", &[WORKFLOW])?,
            github(LEFT, &[]),
        ),
        ("another commit", moved, github(LEFT, &[])),
        (
            "shown from elsewhere",
            same()?,
            github(&"d".repeat(40), &[]),
        ),
        ("main changed the file", same()?, github(LEFT, &[WORKFLOW])),
        (
            "from outside",
            Pr::by(OTHER, "grace", "main")?,
            github(LEFT, &[]),
        ),
    ];
    for (why, link, github) in cases {
        let desk = let_go(&[("team-lead", Decision::Approve)])?;
        let pushed = desk.co("developer").read_on_push(
            &github,
            &desk.task,
            &link.pr,
            &link.files,
        )?;
        assert_eq!(pushed, None, "{why}");
    }
    Ok(())
}
