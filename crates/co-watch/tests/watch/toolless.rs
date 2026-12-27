//! Which members the leads hear of as without the tools each member is given, and when.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::PathBuf,
};

use co_core::{
    MANAGER,
    TEAM_LEAD,
};
use co_messages::messages::record::Wake;
use co_session::transcript::Transcript;
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    safeguards::{
        Row,
        Staffed,
    },
    toolless::{
        Given,
        Read,
        Toolless,
        ToollessTold,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

/// The members with the transcript each has.
struct Desks(Vec<(&'static str, PathBuf)>);

impl Staffed for Desks {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        let each = self.0.iter();
        each.map(|(member, path)| ((*member).to_owned(), Transcript::at(path.clone())))
            .collect()
    }

    fn rows(&self, _: &str) -> Vec<Row> {
        Vec::new()
    }
}

/// Every member is given the server `till`.
struct Till;

impl Given for Till {
    fn servers(&self) -> BTreeSet<String> {
        BTreeSet::from(["till".to_owned()])
    }
}

/// A line of a transcript whose fields `fields` name the tools that came and went.
fn listed(fields: &str) -> String {
    format!(
        r#"{{"type":"attachment","attachment":{{"type":"deferred_tools_delta",{fields}}}}}"#
    )
}

/// The duty over ada, whose transcript is a file, and the record it keeps.
struct Shop {
    folder: TempDir,
    duty: Toolless<Desks, Till>,
    told: ToollessTold,
}

impl Shop {
    fn open() -> Shop {
        let folder = tempfile::tempdir().expect("a folder");
        let ada = folder.path().join("ada.jsonl");
        fs::write(&ada, "").expect("a transcript");
        Shop {
            duty: Toolless {
                staff: Desks(vec![("ada", ada)]),
                given: Till,
                read: Read::default(),
            },
            folder,
            told: ToollessTold::default(),
        }
    }

    /// What a pass tells after `line` was added.
    fn after(&mut self, line: &str) -> Vec<Tell> {
        let path = self.folder.path().join("ada.jsonl");
        let mut file = OpenOptions::new()
            .append(true)
            .open(path)
            .expect("the transcript");
        writeln!(file, "{line}").expect("a line");
        self.pass()
    }

    fn pass(&mut self) -> Vec<Tell> {
        let Ok(tells) = self.duty.pass(&mut self.told, Timestamp::UNIX_EPOCH);
        tells
    }
}

/// Breaks: tell at the first pass that misses the tool, or at each; forget that the leads heard; tell of one whose
/// transcript lists no tools yet.
#[test]
fn the_leads_hear_once_of_a_member_whose_session_stays_without_a_given_tool() {
    let mut shop = Shop::open();
    assert_eq!(shop.pass(), [], "nothing listed yet");
    assert_eq!(
        shop.after(&listed(r#""addedNames":["WebSearch"]"#)),
        [],
        "it may be late"
    );

    let tells = shop.pass();
    let to: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(to, [MANAGER, TEAM_LEAD]);
    for tell in &tells {
        assert!(tell.notice && tell.wake == Wake::Now, "{tell:?}");
        assert!(
            tell.text.contains("ada") && tell.text.contains("`till`"),
            "{}",
            tell.text
        );
    }
    assert_eq!(shop.pass(), [], "told once");

    assert_eq!(
        shop.after(&listed(r#""addedNames":["mcp__till__open"]"#)),
        [],
        "it has it"
    );
    assert_eq!(
        shop.after(&listed(
            r#""addedNames":[],"removedNames":["mcp__till__open"]"#
        )),
        []
    );
    assert_eq!(shop.pass().len(), 2, "lost again");
}

/// Breaks: read a transcript again that did not grow; keep what one said that grew.
#[test]
fn a_transcript_that_did_not_grow_is_not_read_again() {
    let mut shop = Shop::open();
    let path = shop.folder.path().join("ada.jsonl");
    let (with, without) = (
        r#""addedNames":["mcp__till__open"]"#,
        r#""addedNames":["mcp__tray__open"]"#,
    );
    assert_eq!(shop.after(&listed(with)), []);

    // As long as before, so only a read would show the other tool.
    fs::write(&path, format!("{}\n", listed(without))).expect("the transcript");
    assert_eq!(shop.pass(), []);
    assert_eq!(shop.pass(), [], "it says what it said");

    assert_eq!(shop.after(""), [], "read again, it may be late");
    assert_eq!(shop.pass().len(), 2, "it lacks the tool");
}
