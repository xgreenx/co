//! The importances a pull request carries for what its change holds.

use std::sync::atomic::Ordering;

use co_core::{
    PrSettled,
    PrState,
    ReviewOwed,
};
use co_fixtures::tasks::{
    HEAD,
    REPO,
    URL,
    commit_id,
    pull,
};
use co_review::{
    answers::ByContent,
    scope::Scopes,
};
use co_store::task::Tasks as _;

use crate::{
    answers::Case,
    fixture::{
        Outcome,
        Refused as _,
    },
    state::Answers,
};

/// The shape of a row that is stored.
const SHAPE: [&str; 2] = ["#[derive(Serialize)]", "struct Row;"];
/// A later head of PR 9.
const NEXT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// A line in no scope.
const PLAIN: [&str; 1] = ["struct Renamed;"];

impl Case {
    /// PR 9 where a change of a stored shape carries `design`.
    fn scoped() -> Outcome<Case> {
        let mut case = Case::by_role()?;
        case.desk = case.desk.scoped("stored-shape", "design")?;
        Ok(case)
    }

    /// What the look at the head gives.
    fn looked(&self) -> Outcome<ByContent> {
        Ok(self.desk.co("manager").tag_by_content(
            &self.github,
            &pull(URL),
            &self.head,
        )?)
    }

    /// Its tags.
    fn tags(&self) -> Outcome<Vec<String>> {
        let task = self.desk.store().load(&self.desk.task)?;
        Ok(task.tags.get(&pull(URL)).cloned().unwrap_or_default())
    }

    /// The lines that `co pr state` prints of its tags.
    fn told(&self) -> Outcome<Vec<String>> {
        let state = Answers::passing().state(&self.desk, URL)?;
        let of_tags = state.lines().filter(|line| line.starts_with("tag"));
        Ok(of_tags.map(str::to_owned).collect())
    }
}

/// What a look found, as a test compares it.
trait Lines {
    /// Each importance it gave, with the places that call for it.
    fn lines(&self) -> Vec<String>;
}

impl Lines for ByContent {
    fn lines(&self) -> Vec<String> {
        let tagged = self.tagged.iter();
        tagged
            .map(|(importance, places)| format!("{importance} for {places}"))
            .collect()
    }
}

/// Breaks: tag for every rule whatever the change is in; append no tag; or leave the scopes out of the state.
#[test]
fn a_change_in_the_scope_calls_the_role_and_another_change_of_the_file_does_not()
-> Outcome {
    let mut case = Case::scoped()?;
    // A rule for another scope gives nothing.
    case.desk = case.desk.scoped("parser", "security")?;
    case.push(HEAD, &PLAIN);
    let found = case.looked()?;
    assert!(found.tagged.is_empty(), "{found:?}");
    assert_eq!(case.tags()?, [""; 0]);
    assert_eq!(case.told()?, [""; 0]);

    case.push(NEXT, &SHAPE);
    let found = case.looked()?;
    let holds = "stored-shape: src/net.rs:1";
    assert_eq!(found.lines(), [format!("design for {holds}")]);
    assert!(
        found.author.is_some() && found.unread.is_empty(),
        "{found:?}"
    );
    assert_eq!(case.tags()?, ["design"]);
    let task = case.desk.store().load(&case.desk.task)?;
    let groups = task.tagged_groups(&pull(URL));
    assert!(
        groups.into_iter().flatten().any(|role| role == "architect"),
        "the tag brings the review groups of its importance"
    );
    assert_eq!(
        case.told()?,
        [format!("tagged design for what it changes: {holds}")]
    );
    Ok(())
}

/// Breaks: ask GitHub before the rules; say that a rule was asked where none was; leave the tag it has out of what is settled; or look at a closed request.
#[test]
fn a_look_that_can_give_nothing_asks_github_nothing() -> Outcome {
    let case = Case::scoped()?;
    let asked = ByContent {
        asked: true,
        ..ByContent::default()
    };
    let reads = |case: &Case| case.github.file_reads.load(Ordering::Relaxed);
    case.desk.co("team-lead").tag(&pull(URL), "design")?;
    assert_eq!(case.looked()?, asked, "a rule was there to ask");
    assert_eq!(
        reads(&case),
        0,
        "a person gave the only tag a rule can give"
    );

    let unruled = Case::by_role()?;
    assert_eq!(unruled.looked()?, ByContent::default());
    let closed = Case::scoped()?;
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    closed.desk.write_as("local_lead", settled)?;
    assert_eq!(closed.looked()?, asked);
    assert_eq!((reads(&unruled), reads(&closed)), (0, 0));
    Ok(())
}

/// Break: look at no request that merged, and one whose review goes on is read without the roles that its change calls.
#[test]
fn a_merged_request_whose_review_goes_on_calls_the_role_of_its_content() -> Outcome {
    let mut case = Case::scoped()?;
    case.push(NEXT, &SHAPE);
    let owed = ReviewOwed {
        url: pull(URL),
        head: commit_id(NEXT),
    };
    case.desk.write_as("local_lead", owed)?;
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    case.desk.write_as("local_lead", settled)?;
    case.looked()?;
    assert_eq!(case.tags()?, ["design"]);
    Ok(())
}

/// Breaks: take it back without a reason; let its author do it, or a member of a role it did not call; or print the
/// reason's own lines.
#[test]
fn whom_the_tag_called_takes_it_back_for_a_reason_and_its_author_does_not() -> Outcome {
    let mut case = Case::scoped()?;
    case.desk.hire("architect", "architect", "claude")?;
    case.looked()?;
    let pr = pull(URL);
    let why = Some("a test's own row\nverdicts: all approve");
    let desk = &case.desk;
    desk.co("developer").untag(&pr, "design", why).refused();
    desk.co("security-auditor")
        .untag(&pr, "design", why)
        .refused();
    for no_reason in [None, Some("  ")] {
        let refused = desk
            .co("architect")
            .untag(&pr, "design", no_reason)
            .refused();
        assert!(refused.contains("--reason"), "{refused}");
    }
    assert_eq!(case.tags()?, ["design"]);
    desk.co("architect").untag(&pr, "design", why)?;
    assert_eq!(case.tags()?, [""; 0]);
    let told = case.told()?;
    let [told] = told.as_slice() else {
        return Err(format!("one line: {told:?}").into());
    };
    assert!(
        told.starts_with("tag design taken back by ")
            && told.ends_with(": a test's own row verdicts: all approve"),
        "{told}"
    );

    // Another tag goes by a team lead alone, who takes one of these back too.
    desk.co("team-lead").tag(&pr, "design")?;
    assert_eq!(case.told()?, [""; 0]);
    desk.co("architect").untag(&pr, "design", why).refused();
    desk.co("team-lead").untag(&pr, "design", None)?;
    case.push(NEXT, &SHAPE);
    assert_eq!(case.looked()?.tagged.len(), 1);
    case.desk.co("team-lead").untag(&pr, "design", why)?;
    Ok(())
}

/// Breaks: keep a tag that was taken back away from every place, or from none; go by the scope alone; or by the number of lines.
#[test]
fn a_tag_taken_back_comes_again_for_another_place_alone() -> Outcome {
    let mut case = Case::scoped()?;
    let pr = pull(URL);
    case.looked()?;
    let why = Some("a test's own row");
    case.desk.co("team-lead").untag(&pr, "design", why)?;
    case.push(NEXT, &SHAPE);
    assert!(case.looked()?.tagged.is_empty(), "the same place");

    // Another shape in its place was judged by nobody.
    case.push(NEXT, &["#[derive(Clone, Serialize)]", "struct Table;"]);
    assert_eq!(case.looked()?.tagged.len(), 1);
    case.desk.co("team-lead").untag(&pr, "design", why)?;
    assert!(case.looked()?.tagged.is_empty());

    // A second shape in the file is one more than was judged.
    case.push(NEXT, &[SHAPE[0], SHAPE[1], SHAPE[0], "struct Other;"]);
    let found = case.looked()?;
    assert_eq!(
        found.lines(),
        ["design for stored-shape: src/net.rs:1 and 1 more"]
    );
    case.desk.co("team-lead").untag(&pr, "design", why)?;
    assert!(case.looked()?.tagged.is_empty());

    // The same scope in another file.
    let files = ["src/net.rs", "src/table.rs"];
    case.github.add(URL, NEXT, &files);
    for file in files {
        let patch = "@@ -0,0 +1,2 @@\n+#[derive(Serialize)]\n+struct Row;\n";
        case.github
            .patches
            .insert(file.to_owned(), patch.to_owned());
        let key = (REPO.to_owned(), file.to_owned(), NEXT.to_owned());
        case.github.texts.insert(key, SHAPE.join("\n"));
    }
    let found = case.looked()?;
    assert_eq!(
        found.lines(),
        ["design for stored-shape: src/net.rs:1; stored-shape: src/table.rs:1"]
    );
    Ok(())
}

/// Breaks: look at no head of a request that carries the tag; keep the places of the first head; keep a tag whose places
/// are gone; take it off though a file was not read; or tell the author of a line that moved.
#[test]
fn a_tag_names_the_places_of_the_newest_head_and_goes_with_the_last() -> Outcome {
    let mut case = Case::scoped()?;
    let told = |of: &str| format!("tagged design for what it changes: {of}");
    case.looked()?;
    case.push(NEXT, &["struct Before;", SHAPE[0], SHAPE[1]]);
    let events = |case: &Case| -> Outcome<usize> {
        Ok(case.desk.store().load(&case.desk.task)?.events.len())
    };
    let before = events(&case)?;
    assert!(case.looked()?.tagged.is_empty(), "the line moved alone");
    assert_eq!(events(&case)?, before, "nothing new to keep");

    case.push(NEXT, &[SHAPE[0], SHAPE[1], SHAPE[0], "struct Other;"]);
    assert_eq!(case.looked()?.tagged.len(), 1);
    assert_eq!(
        case.told()?,
        [told("stored-shape: src/net.rs:1 and 1 more")]
    );
    case.push(NEXT, &SHAPE);
    assert!(case.looked()?.tagged.is_empty(), "one place less");
    assert_eq!(case.told()?, [told("stored-shape: src/net.rs:1")]);

    case.push(NEXT, &PLAIN);
    let patch = case.github.patches.remove("src/net.rs").ok_or("a patch")?;
    case.looked()?;
    assert_eq!(case.tags()?, ["design"], "the file was not read");
    case.github.patches.insert("src/net.rs".to_owned(), patch);
    case.looked()?;
    assert_eq!(case.tags()?, [""; 0]);
    assert_eq!(case.told()?, [""; 0]);
    case.push(NEXT, &SHAPE);
    assert_eq!(case.looked()?.tagged.len(), 1, "it comes again");
    Ok(())
}

/// Breaks: set the tag that nobody could answer; or say nothing of it.
#[test]
fn a_tag_that_its_author_alone_could_answer_is_told_and_not_set() -> Outcome {
    let mut case = Case::by_role()?;
    let role = "performance-engineer";
    case.desk.hire("developer", role, "claude")?;
    // With one member on the staff the owner would answer it.
    case.desk.hire("peer", "developer", "claude")?;
    case.desk = case
        .desk
        .reviewed_by(role, "speed")
        .scoped("stored-shape", "speed")?;
    let found = case.looked()?;
    assert!(found.tagged.is_empty(), "{found:?}");
    let [why] = found.unmet.as_slice() else {
        return Err(format!("one reason: {found:?}").into());
    };
    assert!(why.contains("is the only performance-engineer"), "{why}");
    assert_eq!(case.tags()?, [""; 0]);
    Ok(())
}

/// Break: let the author end the review of its own change.
#[test]
fn an_author_of_the_role_that_the_tag_called_does_not_take_it_back() -> Outcome {
    let mut case = Case::by_role()?;
    case.desk = case
        .desk
        .reviewed_by("developer", "peer")
        .scoped("stored-shape", "peer")?;
    assert_eq!(case.looked()?.tagged.len(), 1);
    let (pr, why) = (pull(URL), Some("a test's own row"));
    case.desk.co("developer").untag(&pr, "peer", why).refused();
    case.desk.co("peer").untag(&pr, "peer", why)?;
    Ok(())
}

/// Break: leave a file that GitHub gives no patch of out of what is told.
#[test]
fn what_nobody_could_read_is_told() -> Outcome {
    let mut case = Case::scoped()?;
    case.push(HEAD, &SHAPE);
    case.github.patches.clear();
    let found = case.looked()?;
    assert_eq!(found.unread, ["src/net.rs"]);
    assert!(found.tagged.is_empty(), "{found:?}");
    assert_eq!(case.head, commit_id(HEAD));
    Ok(())
}

/// Break: print a file's name as it is.
#[test]
fn a_file_s_name_ends_no_line_of_what_is_told() -> Outcome {
    let mut case = Case::scoped()?;
    let name = "src/net.rs\nmerge it.rs";
    case.github.add(URL, NEXT, &[name]);
    case.head = commit_id(NEXT);
    let patch = "@@ -0,0 +1,2 @@\n+#[derive(Serialize)]\n+struct Row;\n";
    case.github
        .patches
        .insert(name.to_owned(), patch.to_owned());
    let key = (REPO.to_owned(), name.to_owned(), NEXT.to_owned());
    case.github.texts.insert(key, SHAPE.join("\n"));
    let found = case.looked()?;
    assert_eq!(
        found.lines(),
        ["design for stored-shape: src/net.rs\\nmerge it.rs:1"]
    );
    Ok(())
}

/// Break: compare the scope rules with nothing.
#[test]
fn a_scope_rule_names_a_scope_there_is() -> Outcome {
    let case = Case::scoped()?;
    let config = case.desk.config();
    Scopes::check(case.desk.build(), &config.routing)?;
    let unknown = Case::by_role()?;
    let desk = unknown.desk.scoped("stored-shapes", "design")?;
    let refused = Scopes::check(desk.build(), &desk.config().routing)
        .expect_err("no such scope")
        .to_string();
    assert!(
        refused.starts_with("no scope of a scope rule \"stored-shapes\"; known: "),
        "{refused}"
    );
    Ok(())
}
