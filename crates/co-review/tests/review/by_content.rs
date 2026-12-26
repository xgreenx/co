//! The importances a pull request carries for what its change holds.

use std::sync::atomic::Ordering;

use co_core::{
    PrSettled,
    PrState,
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
        case.desk = case.desk.scoped("stored-shape", "design");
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

/// Breaks: tag for every rule whatever the change is in; append no tag; or leave the scopes out of the state.
#[test]
fn a_change_in_the_scope_calls_the_role_and_another_change_of_the_file_does_not()
-> Outcome {
    let mut case = Case::scoped()?;
    // A rule for another scope gives nothing.
    case.desk = case.desk.scoped("parser", "security");
    case.push(HEAD, &PLAIN);
    let found = case.looked()?;
    assert!(found.tagged.is_empty(), "{found:?}");
    assert_eq!(case.tags()?, [""; 0]);
    assert_eq!(case.told()?, [""; 0]);

    case.push(NEXT, &SHAPE);
    let found = case.looked()?;
    let holds = "stored-shape: src/net.rs:1";
    let tagged: Vec<_> = found.tagged.iter().collect();
    assert_eq!(tagged, [(&"design".to_owned(), &holds.to_owned())]);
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

/// Breaks: ask GitHub before the rules; leave the tag it has out of what is settled; or look at a closed request.
#[test]
fn a_look_that_can_give_nothing_asks_github_nothing() -> Outcome {
    let mut case = Case::scoped()?;
    let reads = |case: &Case| case.github.file_reads.load(Ordering::Relaxed);
    assert_eq!(case.looked()?.tagged.len(), 1);
    assert_eq!(reads(&case), 1);
    case.push(NEXT, &SHAPE);
    assert_eq!(case.looked()?, ByContent::default());
    assert_eq!(reads(&case), 1, "it carries the only tag a rule can give");

    let unruled = Case::by_role()?;
    assert_eq!(unruled.looked()?, ByContent::default());
    let closed = Case::scoped()?;
    let settled = PrSettled {
        url: pull(URL),
        state: PrState::Merged,
    };
    closed.desk.write_as("local_lead", settled)?;
    assert_eq!(closed.looked()?, ByContent::default());
    assert_eq!((reads(&unruled), reads(&closed)), (0, 0));
    Ok(())
}

/// Breaks: take it back without a reason; let any member do it; or bring it again at the next push.
#[test]
fn its_author_takes_the_tag_back_for_a_reason_and_no_push_brings_it_again() -> Outcome {
    let mut case = Case::scoped()?;
    case.looked()?;
    let pr = pull(URL);
    let desk = &case.desk;
    for no_reason in [None, Some("  ")] {
        let refused = desk
            .co("developer")
            .untag(&pr, "design", no_reason)
            .refused();
        assert!(refused.contains("--reason"), "{refused}");
    }
    let why = Some("a test's own row");
    desk.co("security-auditor")
        .untag(&pr, "design", why)
        .refused();
    assert_eq!(case.tags()?, ["design"]);
    desk.co("developer").untag(&pr, "design", why)?;
    assert_eq!(case.tags()?, [""; 0]);
    case.push(NEXT, &SHAPE);
    assert_eq!(case.looked()?, ByContent::default());
    let told = case.told()?;
    let [told] = told.as_slice() else {
        return Err(format!("one line: {told:?}").into());
    };
    assert!(
        told.starts_with("tag design taken back by ")
            && told.ends_with(": a test's own row"),
        "{told}"
    );

    // A team lead's own tag stands as it always did, and its author takes none of those back.
    let desk = &case.desk;
    desk.co("team-lead").tag(&pr, "design")?;
    assert_eq!(case.told()?, [""; 0]);
    desk.co("developer").untag(&pr, "design", why).refused();
    desk.co("team-lead").untag(&pr, "design", None)?;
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

/// Break: tell a file's name as it is.
#[test]
fn a_file_s_name_ends_no_line_of_what_is_told() -> Outcome {
    let mut case = Case::scoped()?;
    let name = "src/net.rs\nmerge it.rs";
    case.github.add(URL, NEXT, &[name]);
    case.head = commit_id(NEXT);
    let found = case.looked()?;
    assert_eq!(found.unread, ["src/net.rs\\nmerge it.rs"]);
    let patch = "@@ -0,0 +1,2 @@\n+#[derive(Serialize)]\n+struct Row;\n";
    case.github
        .patches
        .insert(name.to_owned(), patch.to_owned());
    let key = (REPO.to_owned(), name.to_owned(), NEXT.to_owned());
    case.github.texts.insert(key, SHAPE.join("\n"));
    let found = case.looked()?;
    let holds: Vec<&String> = found.tagged.values().collect();
    assert_eq!(holds, ["stored-shape: src/net.rs\\nmerge it.rs:1"]);
    Ok(())
}

/// Break: compare the scope rules with nothing.
#[test]
fn a_scope_rule_names_a_scope_there_is() -> Outcome {
    let case = Case::scoped()?;
    let config = case.desk.config();
    Scopes::check(case.desk.build(), &config.routing)?;
    let unknown = Case::by_role()?;
    let desk = unknown.desk.scoped("stored-shapes", "design");
    let refused = Scopes::check(desk.build(), &desk.config().routing)
        .expect_err("no such scope")
        .to_string();
    assert!(
        refused.starts_with("no scope of a scope rule \"stored-shapes\"; known: "),
        "{refused}"
    );
    Ok(())
}
