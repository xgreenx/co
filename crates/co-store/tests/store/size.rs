//! The sizes of the company: who takes work at each, who rests, and the lines that say so.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
};

use co_core::{
    Build,
    Limit,
    Never,
    StaffLimits,
};
use co_fixtures::{
    member_name,
    staff::hired,
};
use co_store::{
    log::LogRow as _,
    roster::{
        InHand,
        Resized,
        Resizing,
        Roster,
        Sizes,
    },
};
use jiff::Timestamp;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const SIZES: &str = r#"
[small]
others = 0
roles = { manager = 1, developer = 2 }

[full]
others = "all"
roles = {}
"#;
const NOW: &str = "2026-12-17T12:00:00Z";
const BY: &str = "local_lead";

/// The sizes that a file with `text` gives.
fn sizes(text: &str) -> Outcome<Sizes> {
    let build = tempfile::tempdir()?;
    fs::write(build.path().join(Sizes::FILE), text)?;
    Ok(Sizes::of(&Build::at(build.path()))?.ok_or("the file is there")?)
}

/// A staff with its log, whose members' hands a test fills.
struct Staff {
    log: String,
    hands: BTreeMap<String, InHand>,
    limits: StaffLimits,
    /// Who sets the size.
    by: &'static str,
}

impl Staff {
    /// A manager, an operator and four developers.
    fn new() -> Staff {
        let members = [
            ("mia", "manager"),
            ("ops-1", "release-operator"),
            ("dev-1", "developer"),
            ("dev-2", "developer"),
            ("dev-3", "developer"),
            ("dev-4", "developer"),
        ];
        let line = |(name, role)| {
            let session = format!("local_{name}");
            hired("2026-12-17T10:00:00+00:00", &session, name, role) + "\n"
        };
        Staff {
            log: members.map(line).concat(),
            hands: BTreeMap::new(),
            limits: StaffLimits::default(),
            by: BY,
        }
    }

    fn roster(&self) -> Outcome<Roster> {
        Ok(self.log.parse()?)
    }

    fn holds(&mut self, name: &str, hand: InHand) {
        self.hands.insert(format!("local_{name}"), hand);
    }

    /// The staff at the size `name`, where `keep` stay first.
    fn sized(&self, name: &str, keep: &[&str]) -> Outcome<Resized> {
        let sizes = sizes(SIZES)?;
        let keep: BTreeSet<String> = keep.iter().map(|one| one.to_string()).collect();
        let resizing = Resizing {
            name,
            size: sizes.size(name)?,
            by: self.by,
            keep: &keep,
            limits: &self.limits,
            hands: &self.hands,
        };
        Ok(resizing.of(&self.roster()?)?)
    }

    /// Writes what `resized` says to the log.
    fn becomes(&mut self, resized: &Resized) -> Outcome {
        for line in resized.lines(BY, NOW.parse()?) {
            self.log += &(line.line()? + "\n");
        }
        Ok(())
    }

    /// The names of those at rest.
    fn resting(&self) -> Outcome<Vec<String>> {
        let roster = self.roster()?;
        let names = roster.members().iter().map(|member| member.name.clone());
        Ok(names
            .filter(|name| roster.rest_of(name).is_some())
            .collect())
    }
}

/// Breaks: choose by the name alone, so that a member is put to rest while another idles; put an open request before a row in
/// work; or count a row that the plan only means for a member.
#[test]
fn who_has_work_in_hand_stays_before_who_has_not() -> Outcome {
    let mut staff = Staff::new();
    staff.holds(
        "dev-2",
        InHand {
            meant: vec!["T-0001/Soup".parse()?],
            ..InHand::default()
        },
    );
    staff.holds(
        "dev-3",
        InHand {
            asks: 1,
            ..InHand::default()
        },
    );
    staff.holds(
        "dev-4",
        InHand {
            rows: vec!["T-0001/Menu".parse()?],
            ..InHand::default()
        },
    );
    let small = staff.sized("small", &[])?;
    assert_eq!(
        small.to_string(),
        "small: 3 take work, 3 rest\n\
         take work: dev-4 (T-0001/Menu), dev-3 (an ask to answer), mia\n\
         of them back from a rest: nobody\n\
         rest now: dev-1, dev-2, ops-1\n\
         rest once they are done: nobody\n\
         T-0001/Soup is meant for dev-2, who rests: give it to another\n"
    );
    staff.becomes(&small)?;
    assert_eq!(staff.resting()?, ["ops-1", "dev-1", "dev-2"]);
    let rest = staff.roster()?.rest_of("dev-1").map(ToString::to_string);
    assert!(rest.is_some_and(|rest| rest.ends_with("(the company's size is small)")));
    Ok(())
}

/// Breaks: leave a member at rest that a smaller size put there; give a place or work to one whom somebody put to rest,
/// without its name; write a line for who stands as it should; or begin a rest anew that somebody gives another reason, so
/// that an ask which waits for its end wakes the member.
#[test]
fn a_larger_size_brings_back_everybody_that_a_size_put_to_rest() -> Outcome {
    let mut staff = Staff::new();
    let by_hand = staff.roster()?.put_to_rest(
        "dev-1",
        BY,
        "a pause",
        (NOW.parse()?, &staff.limits),
    )?;
    staff.log += &(by_hand.line()? + "\n");
    let small = staff.sized("small", &[])?;
    let told = small.to_string();
    assert!(told.contains("take work: dev-2, dev-3, mia\n"), "{told}");
    let apart = "stay at rest, since somebody put them there: dev-1\n";
    assert!(told.contains(apart), "{told}");
    staff.becomes(&small)?;
    assert_eq!(staff.resting()?, ["ops-1", "dev-1", "dev-4"]);
    assert_eq!(staff.sized("small", &[])?.lines(BY, NOW.parse()?), []);
    let full = staff.sized("full", &[])?;
    let back = "of them back from a rest: dev-4, ops-1\n";
    assert!(full.to_string().contains(back), "{full}");
    staff.becomes(&full)?;
    assert_eq!(staff.resting()?, ["dev-1"]);
    let later = "2026-12-17T13:00:00Z".parse()?;
    let again = staff.roster()?.put_to_rest(
        "dev-1",
        BY,
        "a longer pause",
        (later, &staff.limits),
    )?;
    staff.log += &(again.line()? + "\n");
    let rest = staff.roster()?.rest_of("dev-1").cloned().ok_or("a rest")?;
    let since: Timestamp = NOW.parse()?;
    assert_eq!(
        (rest.at, rest.why.as_str()),
        (since.into(), "a longer pause")
    );
    let named = staff.sized("full", &["dev-1"])?;
    staff.becomes(&named)?;
    assert_eq!(staff.resting()?, Vec::<String>::new());
    Ok(())
}

/// Breaks: let who sets the size put itself to rest, or stay before one it names; or choose by the letters of a name, by
/// which `dev-10` comes before `dev-2`.
#[test]
fn who_sets_the_size_stays_and_then_who_was_hired_first() -> Outcome {
    let mut staff = Staff::new();
    staff.log = staff.log.replace("dev-3", "dev-10");
    staff.log = staff.log.replace("dev-1\"", "dev-5\"");
    let small = |staff: &Staff, keep: &[&str]| -> Outcome<String> {
        let told = staff.sized("small", keep)?.to_string();
        let line = told.lines().nth(1).ok_or("who takes work")?;
        Ok(line.to_owned())
    };
    assert_eq!(small(&staff, &[])?, "take work: dev-5, dev-2, mia");
    staff.by = "local_dev-4";
    assert_eq!(small(&staff, &[])?, "take work: dev-4, dev-5, mia");
    assert_eq!(small(&staff, &["dev-2"])?, "take work: dev-2, dev-4, mia");
    Ok(())
}

/// Breaks: put the last manager at work to rest, or count one whom the limits keep off as at work; or set a size at which each manager rests.
#[test]
fn a_manager_is_always_at_work() -> Outcome {
    let mut staff = Staff::new();
    let rest = |staff: &Staff, name: &str| -> Outcome<_> {
        Ok(staff.roster()?.put_to_rest(
            name,
            BY,
            "a pause",
            (NOW.parse()?, &staff.limits),
        ))
    };
    let refused = rest(&staff, "mia")?.err().map(|why| why.to_string());
    assert_eq!(
        refused.as_deref(),
        Some(
            "mia is the last manager at work, who hears what nobody else can: end another one's rest first"
        )
    );
    let session = "local_max";
    staff.log += &(hired("2026-12-17T10:00:00+00:00", session, "max", "manager") + "\n");
    let paused = rest(&staff, "mia")??;
    staff.log += &(paused.line()? + "\n");
    assert!(rest(&staff, "max")?.is_err(), "mia rests already");
    staff.limits.limits = vec![Limit {
        member: member_name("max"),
        never: Never::Anything,
        reason: "a test".into(),
    }];
    let mut alone = Staff::new();
    alone.log += &(hired("2026-12-17T10:00:00+00:00", session, "max", "manager") + "\n");
    alone.limits = staff.limits.clone();
    assert!(rest(&alone, "mia")?.is_err(), "max is kept off");
    let refused = staff.sized("small", &[]).err().map(|why| why.to_string());
    assert_eq!(
        refused.as_deref(),
        Some("each manager rests: name the one who works with --keep")
    );
    staff.sized("small", &["mia"])?;
    Ok(())
}

/// Breaks: let a named member rest; count a row as something to end before the rest, or say nothing of it; take more names than there are places; or give a place to one whom the limits keep off.
#[test]
fn a_named_member_stays_where_there_is_a_place() -> Outcome {
    let mut staff = Staff::new();
    let mut writes = |name| {
        let rows = vec!["T-0001/Menu".parse()?];
        staff.holds(
            name,
            InHand {
                rows,
                ..InHand::default()
            },
        );
        Ok::<_, Box<dyn Error>>(())
    };
    writes("dev-1")?;
    writes("dev-2")?;
    let kept = staff.sized("small", &["dev-4"])?.to_string();
    let told = "take work: dev-4, dev-1 (T-0001/Menu), mia\n";
    assert!(kept.contains(told), "{kept}");
    assert!(kept.contains("rest once they are done: nobody\n"), "{kept}");
    let waits = "T-0001/Menu waits until the rest of dev-2 ends, unless `co plan` gives it to another\n";
    assert!(kept.contains(waits), "{kept}");
    let refused = |keep: &[&str]| match staff.sized("small", keep) {
        Ok(resized) => format!("no refusal: {resized}"),
        Err(why) => why.to_string(),
    };
    assert_eq!(
        refused(&["dev-1", "dev-2", "dev-3"]),
        "--keep names more members of the role developer than small has places: 2"
    );
    assert!(refused(&["dev-9"]).starts_with("no member \"dev-9\" on the staff"));
    staff.limits.limits = vec![Limit {
        member: member_name("dev-1"),
        never: Never::Anything,
        reason: "a test".into(),
    }];
    let off = staff.sized("small", &[])?.to_string();
    assert!(
        off.contains("take work: dev-2 (T-0001/Menu), dev-3, mia\n"),
        "{off}"
    );
    let why = match staff.sized("small", &["dev-1"]) {
        Ok(resized) => format!("no refusal: {resized}"),
        Err(why) => why.to_string(),
    };
    assert_eq!(
        why,
        "--keep dev-1: the limits keep it off, so it takes no work at any size"
    );
    Ok(())
}

/// Breaks: put a member to rest over an ask that came before, as if nothing were left to do; or keep one awake for an ask that
/// came later.
#[test]
fn an_ask_sent_before_the_rest_is_ended_first() -> Outcome {
    let mut staff = Staff::new();
    let since = |sent: &str| -> Outcome<InHand> {
        Ok(InHand {
            unread: Some(sent.parse()?),
            ..InHand::default()
        })
    };
    let early = since("2026-12-17T11:00:00+00:00")?;
    staff.holds("ops-1", early.clone());
    let small = staff.sized("small", &[])?;
    let told = "rest once they are done: ops-1 (an ask to read)\n";
    assert!(small.to_string().contains(told), "{small}");
    staff.becomes(&small)?;
    let roster = staff.roster()?;
    let rest = roster.rest_of("ops-1").ok_or("it rests")?;
    assert!(!early.is_done(rest));
    assert!(since("2026-12-17T13:00:00+00:00")?.is_done(rest));
    Ok(())
}

/// Breaks: read a size with no place for a manager; a number that is a word; or a key that nothing
/// reads.
#[test]
fn a_size_that_cannot_stand_does_not_read() -> Outcome {
    for (text, why) in [
        (
            "[small]\nothers = 0\nroles = { developer = 1 }\n",
            "small has no place for a manager",
        ),
        (
            "[small]\nothers = \"some\"\nroles = {}\n",
            "a number of members, or \"all\"",
        ),
        (
            "[small]\nothers = 1\nroles = {}\nrole = 2\n",
            "unknown field",
        ),
    ] {
        let refused = match sizes(text) {
            Ok(sizes) => format!("it reads: {sizes}"),
            Err(refused) => refused.to_string(),
        };
        assert!(refused.contains(why), "{refused}");
    }
    let refused = sizes(SIZES)?.size("tiny").err().map(|why| why.to_string());
    assert_eq!(
        refused.as_deref(),
        Some("no size \"tiny\": there are full, small")
    );
    Ok(())
}
