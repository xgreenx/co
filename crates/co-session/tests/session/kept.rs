//! What transcripts are read to is kept under one name, so a daemon that reads them alike takes over the reads of the
//! last.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use co_session::conversation::Reads;

use crate::asked::{Fields, Shape};
use crate::company::{Company, LATER, T, instant};

/// Two conversations of a member and one of another, with a line of each kind that a read takes something of.
struct Read {
    company: Company,
}

impl Read {
    fn open() -> Read {
        let mut company = Company::new();
        company.say(
            "dev-1",
            &[
                Fields::typed("words", "go on", T - 60.0),
                Fields::cut("a", T),
                Fields::queued_at("queued", "and then", T + 1.0, Some("human")),
                Fields::said("nobody", Shape::text("whose"), T + 2.0, None),
            ],
        );
        Company::touch(&company.path("dev-1"), T + 3.0);
        company.restart("dev-1", &[Fields::peer("later", T + 60.0), Fields::cut("b", T + 61.0)]);
        company.raw("dev-1", &Fields::typed("tail", "not ended", T + 62.0).written());
        Company::touch(&company.path("dev-1"), T + 63.0);
        company.raw("dev-4", "{\"type\":\"user\",\"x\":\"[Request interrupted by user]\"\n");
        Company::touch(&company.path("dev-4"), T + 64.0);
        Read { company }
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
        for (member, conversation) in [("dev-1", "c-dev-1"), ("dev-1", "c-dev-1-2"), ("dev-4", "c-dev-4")] {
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
/// another time for a cut; leave out the words of a queued prompt.
#[test]
fn transcripts_are_read_to_what_the_name_says() {
    let read = Read::open();
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("reads");
    let fresh = read.named(read.saved(&file), false);

    fs::write(&file, read.named(include_str!("data/kept-reads.txt").to_owned(), true)).expect("a file");
    let kept = Reads::saved(&file).expect("they read");
    kept.save(&file).expect("they save");
    let again = read.named(fs::read_to_string(&file).expect("the reads"), false);

    assert_eq!(
        again, fresh,
        "daemons hold reads this build would not make: first give Reads::NAME a new name, then data/kept-reads.txt \
         is\n{fresh}"
    );
}
