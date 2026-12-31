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

use co_core::TEAM_LEAD;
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

/// The duty over ada and bert, whose transcripts are files, and the record it keeps.
struct Shop {
    folder: TempDir,
    duty: Toolless<Desks, Till>,
    told: ToollessTold,
}

impl Shop {
    fn open() -> Shop {
        let folder = tempfile::tempdir().expect("a folder");
        let desks = ["ada", "bert"].map(|member| {
            let path = folder.path().join(format!("{member}.jsonl"));
            fs::write(&path, "").expect("a transcript");
            (member, path)
        });
        Shop {
            duty: Toolless {
                staff: Desks(desks.into()),
                given: Till,
                read: Read::default(),
            },
            folder,
            told: ToollessTold::default(),
        }
    }

    /// What a pass tells after `line` was added to ada's.
    fn after(&mut self, line: &str) -> Vec<Tell> {
        self.add("ada", line);
        self.pass()
    }

    fn add(&self, member: &str, line: &str) {
        let path = self.folder.path().join(format!("{member}.jsonl"));
        let mut file = OpenOptions::new()
            .append(true)
            .open(path)
            .expect("the transcript");
        writeln!(file, "{line}").expect("a line");
    }

    fn pass(&mut self) -> Vec<Tell> {
        let Ok(tells) = self.duty.pass(&mut self.told, Timestamp::UNIX_EPOCH);
        tells
    }
}

const CAME: &str = r#""addedNames":["mcp__till__open"]"#;
const WENT: &str = r#""removedNames":["mcp__till__open"]"#;
const REFUSED: &str =
    r#""failedMcpServers":[{"name":"till","errorCode":"503","error":"100 are open"}]"#;

/// Breaks: tell at the first pass that misses the tool, or at each; tell of each member alone; read what the
/// server answered from the last member alone; tell of one whose transcript lists no tools yet.
#[test]
fn a_lead_hears_once_of_a_server_with_every_member_that_lacks_its_tools() {
    let mut shop = Shop::open();
    assert_eq!(shop.pass(), [], "nothing listed yet");
    shop.add("bert", &listed(r#""addedNames":["WebSearch"]"#));
    assert_eq!(shop.after(&listed(REFUSED)), [], "it may be late");

    let tells = shop.pass();
    let [tell] = &tells[..] else {
        panic!("one message: {tells:?}");
    };
    assert_eq!(tell.address, TEAM_LEAD);
    assert!(!tell.notice && tell.wake == Wake::Now, "{tell:?}");
    for part in ["ada, bert", "`till`", "100 are open"] {
        assert!(tell.text.contains(part), "{part}: {}", tell.text);
    }
    assert_eq!(shop.pass(), [], "told once");
}

/// Breaks: tell again for a member that comes to lack the tools while another does, also where the one that was told
/// of has them again; never tell again once all had them.
#[test]
fn a_lead_hears_again_only_after_every_member_had_the_tools() {
    let mut shop = Shop::open();
    shop.add("bert", &listed(CAME));
    assert_eq!(shop.after(&listed(REFUSED)), []);
    assert_eq!(shop.pass().len(), 1, "ada lacks it");

    shop.add("bert", &listed(WENT));
    assert_eq!(shop.after(&listed(CAME)), [], "bert lacks it now");
    assert_eq!(shop.pass(), [], "the server was told of");

    shop.add("bert", &listed(CAME));
    assert_eq!(shop.pass(), [], "all have it");
    assert_eq!(shop.after(&listed(WENT)), [], "it may be late");
    assert_eq!(shop.pass().len(), 1, "lost again");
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
    assert_eq!(shop.pass().len(), 1, "it lacks the tool");
}
