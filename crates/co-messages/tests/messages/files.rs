//! The files the owner sends, as they arrive: what each is by its bytes, how much fits, and what is left of one that
//! stops.

use std::{
    fs,
    io::{
        ErrorKind,
        Write as _,
    },
};

use co_messages::files::{
    FileKind,
    FileName,
    Files,
    LARGEST,
    NotASum,
    Stored,
    Sum,
};
use tempfile::TempDir;

struct Desk {
    folder: TempDir,
    files: Files,
}

impl Desk {
    fn open() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        Desk {
            files: Files::beside(folder.path()),
            folder,
        }
    }

    /// The file of `pieces`, which arrive one by one.
    fn arrives(&self, pieces: &[&[u8]]) -> Stored {
        let mut incoming = self.files.receive().expect("a new file");
        for piece in pieces {
            incoming.write_all(piece).expect("a piece");
        }
        incoming.keep().expect("it is kept")
    }

    /// The names in the folder.
    fn names(&self) -> Vec<String> {
        let listed = fs::read_dir(self.folder.path().join("files")).expect("the folder");
        let name = |entry: fs::DirEntry| entry.file_name().into_string().expect("a name");
        listed.map(|entry| name(entry.expect("an entry"))).collect()
    }
}

/// Break: trust the name, or read text by its first bytes alone.
#[test]
fn a_file_is_what_its_bytes_say() {
    let desk = Desk::open();
    let kinds: [(&[&[u8]], FileKind); 12] = [
        (&[b"\x89PNG\r", b"\n\x1a\n\0\0"], FileKind::Png),
        (&[b"\xff\xd8\xff\xe0"], FileKind::Jpeg),
        (&[b"RIFF\x01\x02\x03\x04WEBPVP8 "], FileKind::Webp),
        (&[b"RIFF\x01\x02\x03\x04WAVEfmt "], FileKind::Other),
        (&[b"GIF89a\x01"], FileKind::Gif),
        (&[b"%PDF-1.7\n\x80"], FileKind::Pdf),
        (&["gr\u{fc}n".as_bytes()], FileKind::Text),
        (&[b"gr\xc3", b"\xbcn"], FileKind::Text),
        (&[b"gr\xc3"], FileKind::Other),
        (&[b"text\0"], FileKind::Other),
        (&[b"<html><script>", b"alert(1)</script>"], FileKind::Text),
        (&[b"a text whose end", b" is none \xff"], FileKind::Other),
    ];
    for (pieces, kind) in kinds {
        let stored = desk.arrives(pieces);
        assert_eq!(stored.kind, kind, "{pieces:?}");
        assert_eq!(desk.files.get(&stored.sum).expect("it reads"), Some(stored));
    }
}

/// Break: name each file anew.
#[test]
fn the_same_bytes_are_stored_once_under_their_sum() {
    let desk = Desk::open();
    let stored = desk.arrives(&[b"abc"]);
    let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!((stored.sum.to_string().as_str(), stored.size), (sum, 3));
    assert_eq!(desk.arrives(&[b"a", b"bc"]), stored);
    assert_eq!(desk.names(), [format!("{sum}.txt")]);
}

/// Break: count what the browser says it sends, or leave the part of a file that is given up.
#[test]
fn a_file_past_the_size_is_not_taken_and_leaves_nothing() {
    let desk = Desk::open();
    let piece = vec![b'a'; 1024 * 1024];
    let mut incoming = desk.files.receive().expect("a new file");
    for _ in 0..LARGEST / 1024 / 1024 {
        incoming.write_all(&piece).expect("it fits");
    }
    let more = incoming.write_all(b"a").expect_err("one byte too many");
    assert_eq!(more.kind(), ErrorKind::FileTooLarge);
    drop(incoming);
    assert_eq!(desk.names(), Vec::<String>::new());
}

/// Break: take any text for a sum, and it names a path.
#[test]
fn a_sum_is_64_hex_digits_and_nothing_else() {
    let good = "0f".repeat(32);
    assert!(good.parse::<Sum>().is_ok());
    for bad in [
        &good[1..],
        &good.to_uppercase(),
        "../../words.jsonl",
        &format!("{good}/"),
    ] {
        assert_eq!(bad.parse::<Sum>(), Err(NotASum), "{bad}");
    }
}

/// Break: keep a name as it came.
#[test]
fn a_name_is_one_line_that_hides_nothing() {
    let shown = |name: &str| FileName::from(name.to_owned()).to_string();
    assert_eq!(shown(" a\nb\u{202e}c\u{1b}.png "), "a?b⟨U+202E⟩c?.png");
    assert_eq!(shown("\u{a0} "), "a file");
    assert_eq!(shown(&"x".repeat(500)).len(), 200);
}
