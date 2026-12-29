//! What is read of a file, and what is left out before a person gets it.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Approvals,
    Build,
    Command,
    CommandRunner,
    Config,
    Done,
    Env,
    RunError,
};
use co_reader::{
    Answerer,
    FileContent,
    GivenFile,
    LeftOut,
    Payer,
};

fn approvals() -> Approvals {
    Config::load(&Build::compiled())
        .expect("the build files")
        .approvals
}

/// Why the file `bytes` is left out; none where it is read.
fn left(bytes: &[u8]) -> Option<LeftOut> {
    match FileContent::of(bytes.to_vec().into(), &approvals()) {
        FileContent::Read(_) => None,
        FileContent::Left(why) => Some(why),
    }
}

/// The heads of a picture of each kind, `width` by `height` pixels.
fn pictures(width: u16, height: u16) -> [Vec<u8>; 6] {
    let (w, h) = (u32::from(width), u32::from(height));
    let (wide, high) = (width.to_be_bytes(), height.to_be_bytes());
    let png = [
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
        &w.to_be_bytes(),
        &h.to_be_bytes(),
    ];
    let gif = [
        b"GIF89a".as_slice(),
        &width.to_le_bytes(),
        &height.to_le_bytes(),
    ];
    let jpeg = [
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x11\x08".as_slice(),
        &high,
        &wide,
    ];
    let webp = b"RIFF\0\0\0\0WEBP".as_slice();
    let lossy = [
        webp,
        b"VP8 \0\0\0\0abc\x9d\x01\x2a",
        &width.to_le_bytes(),
        &height.to_le_bytes(),
    ];
    let lossless = ((w - 1) | (h - 1) << 14).to_le_bytes();
    let lossless = [webp, b"VP8L\0\0\0\0\x2f", &lossless];
    let extended = [
        webp,
        b"VP8X\0\0\0\0abcd",
        &(w - 1).to_le_bytes()[..3],
        &(h - 1).to_le_bytes()[..3],
    ];
    [
        png.concat(),
        gif.concat(),
        jpeg.concat(),
        lossy.concat(),
        lossless.concat(),
        extended.concat(),
    ]
}

/// Break: read a side of one kind from the wrong bytes, and a picture of gigabytes passes.
#[test]
fn a_picture_that_unpacks_too_large_is_left_out() {
    for ((width, height), why) in [
        ((800, 600), None),
        ((8_000, 5_000), None),
        ((8_001, 1), Some(LeftOut::Large)),
        ((1, 8_001), Some(LeftOut::Large)),
        ((7_000, 6_000), Some(LeftOut::Large)),
    ] {
        for (n, picture) in pictures(width, height).into_iter().enumerate() {
            assert_eq!(left(&picture), why, "kind {n} at {width} x {height}");
            let cut = &picture[..picture.len() - 1];
            assert_eq!(left(cut), Some(LeftOut::Kind), "kind {n}, cut");
        }
    }
}

/// Break: look for a credential in the part of a text alone that a session reads.
#[test]
fn a_text_with_a_credential_far_down_is_left_out() {
    let lines = "It works.\n".repeat(30_000);
    assert_eq!(left(lines.as_bytes()), None);
    let secret = format!("{lines}ghp_{}\n", "a1".repeat(18));
    assert_eq!(left(secret.as_bytes()), Some(LeftOut::Credential));
}

/// A `claude` that prints `answer` as what it says.
struct Claude(&'static str);

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let argv = command.argv();
        assert!(argv.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(!argv.iter().any(|word| word == "--mcp-config"));
        let line = format!(
            r#"{{"type":"result","total_cost_usd":0.001,"structured_output":{}}}"#,
            self.0
        );
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: line.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: let a file through that the session said nothing of, or that it was not sure about; count the text among the
/// files that were shown, and the wrong one stays out.
#[test]
fn a_file_goes_on_once_a_session_saw_no_credential_in_it() {
    let [picture, ..] = pictures(800, 600);
    let given = |bytes: &[u8]| GivenFile {
        number: 0,
        name: "a".to_owned().into(),
        earlier: false,
        content: FileContent::Read(bytes.to_vec().into()),
    };
    let read = [&b"a log"[..], &picture, b"%PDF-1.7"].map(given);
    let cleaned = |answer| {
        let answerer = Answerer {
            runner: Arc::new(Claude(answer)),
            program: PathBuf::from("claude"),
            model: "a-model".to_owned(),
            payer: Payer::Caller,
            folder: PathBuf::from("/"),
            env: Env::default(),
        };
        let mut files = read.clone();
        answerer.clean(&mut files, 0.05);
        files.map(|file| match file.content {
            FileContent::Read(_) => None,
            FileContent::Left(why) => Some(why),
        })
    };
    let (credential, unchecked) = (Some(LeftOut::Credential), Some(LeftOut::Unchecked));
    for (answer, left) in [
        (
            r#"{"files":[{"file":1,"credential":"no"},{"file":2,"credential":"no"}]}"#,
            [None, None, None],
        ),
        (
            r#"{"files":[{"file":1,"credential":"yes"},{"file":2,"credential":"unsure"}]}"#,
            [None, credential, credential],
        ),
        (
            r#"{"files":[{"file":2,"credential":"yes"},{"file":2,"credential":"no"}]}"#,
            [None, unchecked, credential],
        ),
        ("null", [None, unchecked, unchecked]),
    ] {
        assert_eq!(cleaned(answer), left, "{answer}");
    }
}

/// Breaks: judge a log with its colours, and it is no text, or a credential hides behind one; or take out more than those,
/// and an archive is read as a text.
#[test]
fn a_log_is_read_without_its_colours() {
    let log = b"\x1b[1m\x1b[91merror\x1b[0m: it broke\x1b[K\n";
    let read = FileContent::of(log.to_vec().into(), &approvals());
    let plain = b"error: it broke\n".to_vec().into();
    assert_eq!(read, FileContent::Read(plain));
    let secret = format!("ghp_\x1b[1m{}\x1b[0m\n", "a1".repeat(18));
    assert_eq!(left(secret.as_bytes()), Some(LeftOut::Credential));
    for none in [
        &b"\x1b[0m"[..],
        b"\x1b[0mPK\x03\x04 more",
        b"one.txt\0\0two",
    ] {
        assert_eq!(left(none), Some(LeftOut::Kind));
    }
}
