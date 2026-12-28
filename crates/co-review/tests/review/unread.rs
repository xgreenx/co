//! The merged pull requests that `co take` offers a member to read.

use co_core::{
    Decision,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Verdict,
};
use co_fixtures::{
    pr,
    tasks::{
        HEAD,
        subject,
        verdict_of,
    },
};
use co_store::roster::Roster;

use crate::fixture::{
    Desk,
    Outcome,
};

const ONE: &str = pr!(21);
const TWO: &str = pr!(22);
const THREE: &str = pr!(23);
/// A moment after the merges, which all stand at the desk's first hour.
const NEXT_DAY: &str = "2026-12-18T10:00:00Z";

/// A desk with three developers on the staff.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-a", "dev-b", "dev-c"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk)
}

impl Desk {
    /// `by`'s verdict on `url`, whose head needed one review group for each of `groups`.
    fn judged(&self, url: &str, by: &str, groups: &[&str]) -> Outcome {
        self.write_as(
            by,
            Verdict {
                subject: subject(url).into(),
                required: groups.iter().map(|role| vec![(*role).to_owned()]).collect(),
                ..verdict_of("developer", Decision::Approve)
            },
        )
    }

    /// `url`, linked by `author`, read by `reader` and merged after it.
    fn merged(&self, url: &str, author: &str, reader: &str, groups: &[&str]) -> Outcome {
        let link = PrLinked {
            url: url.parse::<PullRequestRef>()?.into(),
            author: String::new(),
        };
        self.write_as(author, link)?;
        self.judged(url, reader, groups)?;
        self.write_as(
            "manager",
            PrSettled {
                url: url.parse::<PullRequestRef>()?.into(),
                state: PrState::Merged,
            },
        )
    }

    /// The pull requests offered to `key`, in their order.
    fn offered(&self, key: &str) -> Outcome<Vec<PullRequestRef>> {
        let roster = Roster::of(self.store())?;
        let co = self.co(key);
        let unread = co.unread_merges(co.standing(&roster)?)?;
        Ok(unread.0.into_iter().map(|one| one.pr).collect())
    }
}

/// Break: offer it to everybody, and its author or a reader from before the merge is asked to read it once more.
#[test]
fn a_merged_request_is_offered_to_those_who_had_no_part_in_it() -> Outcome {
    let desk = desk()?;
    desk.merged(ONE, "dev-a", "dev-b", &["developer"])?;
    assert_eq!(desk.offered("dev-a")?, []);
    assert_eq!(desk.offered("dev-b")?, []);
    assert_eq!(desk.offered("dev-c")?, [ONE.parse()?]);
    let roster = Roster::of(desk.store())?;
    let co = desk.co("dev-c");
    assert_eq!(
        co.can_take(co.standing(&roster)?)?.to_string(),
        format!(
            "No row is free for you now.\nOr read one of these merged pull requests, which nobody has read since the merge:\n- `co pr diff {ONE}`, then \
             `co verdict {} {ONE} --findings <file> --sha {HEAD}`\n",
            desk.task
        )
    );
    Ok(())
}

/// Breaks: take any verdict after the merge for a new reader's; or leave the request on the list for good.
#[test]
fn a_new_reader_s_verdict_after_the_merge_takes_it_off() -> Outcome {
    let mut desk = desk()?;
    desk.hire("dev-d", "developer", "claude")?;
    desk.merged(ONE, "dev-a", "dev-b", &["developer"])?;
    desk.go_to(NEXT_DAY.parse()?);
    desk.judged(ONE, "dev-b", &["developer"])?;
    assert_eq!(desk.offered("dev-c")?, [ONE.parse()?]);
    desk.judged(ONE, "dev-d", &["developer"])?;
    assert_eq!(desk.offered("dev-c")?, []);
    Ok(())
}

/// Break: know a reader by its session alone, and the one that read it before the merge is asked again from its next.
#[test]
fn a_reader_is_known_by_its_name_in_a_new_session() -> Outcome {
    let desk = desk()?;
    desk.hire_as("dev-b-anew", "dev-e", "developer", "claude")?;
    desk.merged(ONE, "dev-a", "dev-b", &["developer"])?;
    let read = Verdict {
        subject: subject(TWO).into(),
        name: "dev-e".to_owned(),
        ..verdict_of("developer", Decision::Approve)
    };
    desk.write_as("dev-b", read)?;
    desk.merged(TWO, "dev-a", "dev-b", &["developer"])?;
    assert_eq!(desk.offered("dev-b-anew")?, [ONE.parse()?]);
    Ok(())
}

/// Break: sort by the merge alone, or put the newest first.
#[test]
fn the_heaviest_comes_first_then_the_oldest() -> Outcome {
    let mut desk = desk()?;
    desk.merged(ONE, "dev-a", "dev-b", &["developer"])?;
    desk.go_to(NEXT_DAY.parse()?);
    desk.merged(TWO, "dev-a", "dev-b", &["developer"])?;
    desk.merged(THREE, "dev-a", "dev-b", &["developer", "security-auditor"])?;
    assert_eq!(
        desk.offered("dev-c")?,
        [THREE.parse()?, ONE.parse()?, TWO.parse()?]
    );
    Ok(())
}

/// Break: offer each one ever merged.
#[test]
fn one_merged_eight_days_ago_is_offered_no_more() -> Outcome {
    let mut desk = desk()?;
    desk.merged(ONE, "dev-a", "dev-b", &["developer"])?;
    desk.go_to("2026-12-24T09:00:00Z".parse()?);
    assert_eq!(desk.offered("dev-c")?, [ONE.parse()?]);
    desk.go_to("2026-12-25T10:00:00Z".parse()?);
    assert_eq!(desk.offered("dev-c")?, []);
    Ok(())
}
