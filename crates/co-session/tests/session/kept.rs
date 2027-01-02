//! What transcripts are read to is kept under one name, so a daemon that reads them alike takes over the reads of the
//! last.

use std::{
    fs,
    os::unix::fs::MetadataExt as _,
    path::Path,
};

use co_session::{
    conversation::Reads,
    summon::Summon,
};

use crate::{
    asked::{
        CO,
        Fields,
        Shape,
    },
    company::{
        Company,
        LATER,
        T,
        at,
        instant,
    },
};

/// Two conversations of a member and one of another, with a line for each rule by which a read judges one.
struct Read {
    company: Company,
}

impl Read {
    fn open() -> Read {
        let mut company = Company::new();
        company.say("dev-1", &Read::lines());
        Company::touch(&company.path("dev-1"), T + 3.0);
        company.restart(
            "dev-1",
            &[Fields::peer("later", T + 60.0), Fields::cut("b", T + 61.0)],
        );
        company.raw(
            "dev-1",
            &Fields::typed("tail", "not ended", T + 62.0).written(),
        );
        Company::touch(&company.path("dev-1"), T + 63.0);
        let no_entry = Fields {
            origin: Shape::text("human"),
            ..Fields::cut("no entry", T + 61.0)
        };
        company.say("dev-4", &[no_entry]);
        company.raw(
            "dev-4",
            "{\"type\":\"user\",\"x\":\"[Request interrupted by user]\"\n",
        );
        Company::touch(&company.path("dev-4"), T + 64.0);
        Read { company }
    }

    /// A line for each rule, a second apart, each in a folder.
    fn lines() -> Vec<Fields> {
        let wake = Summon {
            ids: vec!["M-1"],
            co: CO,
        };
        let flag = || Shape::Flag(true);
        let typed = |name: &str| Fields::typed(name, name, T);
        let said = |name: &str, kind| Fields::said(name, Shape::text(name), T, kind);
        let blocks = Shape::List(vec![
            Shape::block("text", Shape::text("one")),
            Shape::block("image", Shape::Absent),
            Shape::block("text", Shape::text(" and\n two")),
        ]);
        let lines = vec![
            typed("go on"),
            Fields::typed(
                "reminder",
                "look <system-reminder>aside</system-reminder> here",
                T,
            ),
            Fields::typed(
                "pasted",
                "<pasted_content id=\"1\">theirs</pasted_content> mine",
                T,
            ),
            Fields::said("blocks", blocks, T, Some("human")),
            Fields::typed("command", "<command-name>/clear</command-name>", T),
            said("nobody", None),
            said("peer", Some("peer")),
            said("plugin", Some("plugin")),
            said("task", Some("task-notification")),
            Fields {
                is_meta: flag(),
                ..typed("meta")
            },
            Fields {
                is_compact_summary: flag(),
                ..typed("summary")
            },
            Fields {
                is_sidechain: flag(),
                ..typed("sidechain")
            },
            Fields::said("wake", Shape::text(&wake.to_string()), T, None),
            Fields::said(
                "compacted",
                Shape::text("<local-command-stdout>Compacted </local-command-stdout>"),
                T,
                None,
            ),
            Fields::said(
                "result",
                Shape::List(vec![Shape::block("tool_result", Shape::Absent)]),
                T,
                None,
            ),
            Fields::queued_at("queued", "and then", T, Some("human")),
            Fields::queued_at("queued by a peer", "and then", T, Some("peer")),
            Fields::typed("quoted", "[Request interrupted by user]", T),
            Fields {
                prompt_source: Shape::text("typed"),
                ..Fields::cut("sourced", T)
            },
            Fields::marker("tool use", T, "[Request interrupted by user for tool use]"),
            Fields::cut("a", T),
        ];
        let dated = lines.into_iter().enumerate().map(|(second, line)| Fields {
            timestamp: Shape::text(&at(T - 60.0 + second as f64)),
            cwd: Shape::text("/work"),
            ..line
        });
        [Fields::cut("before any counts", 0.0)]
            .into_iter()
            .chain(dated)
            .collect()
    }

    /// What a daemon that reads them now saves at `file`.
    fn saved(&self, file: &Path) -> String {
        let reads = Reads::default();
        let staff = self.company.staff(&[]);
        let cuts = staff.at(instant(LATER), &reads);
        for member in ["dev-1", "dev-4"] {
            cuts.judge(member, str::to_owned);
        }
        reads.save(file).expect("the reads");
        fs::read_to_string(file).expect("the reads")
    }

    /// `text` with what differs from one run to the next, the folder and the inodes, by names; `back` puts them in again.
    fn named(&self, mut text: String, back: bool) -> String {
        let mut names = Vec::new();
        for (member, conversation) in [
            ("dev-1", "c-dev-1"),
            ("dev-1", "c-dev-1-2"),
            ("dev-4", "c-dev-4"),
        ] {
            let path = self.company.conversation(member, conversation);
            let file = fs::metadata(&path).expect("a transcript");
            let folder = path.parent().expect("its folder").display().to_string();
            names.push((format!("{folder}/"), format!("FOLDER-{member}/")));
            names.push((
                format!("\"ino\":{},", file.ino()),
                format!("\"ino\":\"{conversation}\","),
            ));
        }
        for (here, name) in names {
            text = match back {
                true => text.replace(&name, &here),
                false => text.replace(&here, &name),
            };
        }
        text
    }
}

/// `data/kept-reads.txt` holds the name and what the transcripts are read to, as the build that gave the name saved them.
/// This build has to hold the same once it has read them back, so a change of its other code keeps the name. Breaks: take
/// one of the company's prompts for a person's; leave out the words of a queued prompt, or the folder of any.
#[test]
fn transcripts_are_read_to_what_the_name_says() {
    let read = Read::open();
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("reads");
    let fresh = read.named(read.saved(&file), false);

    fs::write(
        &file,
        read.named(include_str!("data/kept-reads.txt").to_owned(), true),
    )
    .expect("a file");
    let kept = Reads::saved(&file).expect("they read");
    kept.save(&file).expect("they save");
    let again = read.named(fs::read_to_string(&file).expect("the reads"), false);

    assert_eq!(
        again, fresh,
        "daemons hold reads this build would not make: first give NAME of conversation.rs a new value, then data/kept-reads.txt \
         is\n{fresh}"
    );
}
