//! The page's microphone: the owner's recording goes to the speech program in its sandbox, and its text comes back.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use co_core::Way;
use co_core::attached::Sum;
use co_core::daemon::Reply;
use co_messages::word::SpeakerRoute;
use co_shown::Speech;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

use crate::{Answered, Company, Page, cookie};

/// A stand-in for the speech program: it prints how many bytes it heard, its temporary folder and its home, where it
/// has one, then leaves a mark that it ran.
const COUNTS: &str = "#!/bin/sh\n\
    heard=$(/usr/bin/wc -c | /usr/bin/tr -d ' ')\n\
    /usr/bin/touch \"$0.ran\"\n\
    printf '%s %s %s\\n' \"$heard\" \"$TMPDIR\" \"${HOME-none}\"\n";
/// The sandbox the stand-in runs in, which lets it do all it does.
const OPEN: &str = "(version 1)\n(allow default)\n";
/// The largest piece one request carries.
const PIECE: usize = 64 * 1024;

/// The microphone of a page, with its program and sandbox in a folder of their own.
struct Microphone {
    page: Page,
    folder: TempDir,
}

#[derive(Deserialize)]
struct Listening {
    recording: u64,
}

#[derive(Deserialize)]
struct Spoken {
    text: String,
}

impl Microphone {
    /// A page whose daemon answers `owner` to each pass, and whose settings name the stand-in by `sum`; by its own
    /// sum where none is given.
    fn of(owner: bool, sum: Option<Sum>) -> Microphone {
        let folder = tempfile::tempdir().expect("a folder");
        let program = folder.path().join("speech");
        fs::write(&program, COUNTS).expect("the program");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).expect("it runs");
        let sandbox = folder.path().join("speech.sb");
        fs::write(&sandbox, OPEN).expect("the sandbox");
        let own = Sum::from(<[u8; 32]>::from(Sha256::digest(COUNTS)));
        let speech = Speech {
            program,
            sum: sum.unwrap_or(own),
            model: folder.path().join("model"),
            sandbox,
        };
        let company = Company::default().replies::<SpeakerRoute>(&Reply::Answer(owner));
        let page = Page::serving(Way::Inside, None, company, Some(speech));
        Microphone { page, folder }
    }

    fn ran(&self) -> bool {
        self.folder.path().join("speech.ran").exists()
    }

    /// What a page of this site with the owner's pass gets for `body` at `path`.
    fn send(&self, path: &str, body: &str) -> Answered {
        self.page
            .post(path, &format!("{}Press-Pass: {}\r\n", cookie(), "c".repeat(64)), body)
    }

    /// What a page of this site with the owner's pass gets for a piece of `length` bytes that it never sends: a piece
    /// refused before its first byte.
    fn announce(&self, path: &str, length: usize) -> Answered {
        let own = "Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n";
        self.page.send(&format!(
            "POST {path} HTTP/1.1\r\n{}{own}{}Press-Pass: {}\r\nContent-Length: {length}\r\n\r\n",
            crate::OWNER,
            cookie(),
            "c".repeat(64)
        ))
    }

    fn listen(&self) -> u64 {
        let answer = self.send("/speech", "");
        assert_eq!(answer.status, "HTTP/1.1 200 OK", "{}", answer.body);
        serde_json::from_str::<Listening>(&answer.body)
            .expect("a recording")
            .recording
    }

    fn end(&self, recording: u64) -> String {
        let answer = self.send(&format!("/speech/{recording}/end"), "");
        assert_eq!(answer.status, "HTTP/1.1 200 OK", "{}", answer.body);
        serde_json::from_str::<Spoken>(&answer.body).expect("a text").text
    }
}

/// What the stand-in printed: the bytes it heard, its temporary folder and its home.
fn told(text: &str) -> (usize, PathBuf, String) {
    let mut words = text.split(' ');
    let mut next = || words.next().expect("a word").to_owned();
    (next().parse().expect("a count"), PathBuf::from(next()), next())
}

/// Breaks: leave the sound open at the end, and the program waits for more; give the program the server's environment,
/// and it has a home; or keep its folder, which then stays.
#[test]
fn a_recording_reaches_the_program_whole_and_leaves_no_folder() {
    let microphone = Microphone::of(true, None);
    let recording = microphone.listen();
    for piece in ["ab", &"c".repeat(PIECE)] {
        let answer = microphone.send(&format!("/speech/{recording}"), piece);
        assert_eq!(answer.status, "HTTP/1.1 204 No Content");
    }
    let (heard, folder, home) = told(&microphone.end(recording));
    assert_eq!((heard, home.as_str()), (PIECE + 2, "none"));
    assert!(folder.starts_with(std::env::temp_dir()), "{}", folder.display());
    assert!(!Path::new(&folder).exists(), "{}", folder.display());
}

/// Breaks: skip the daemon's word on the pass, ask it only at the start, or hear a page of another site.
#[test]
fn only_a_browser_with_the_owner_s_pass_is_heard() {
    let stranger = Microphone::of(false, None);
    assert_eq!(stranger.send("/speech", "").status, "HTTP/1.1 403 Forbidden");
    assert!(!stranger.ran());
    let owner = Microphone::of(true, None);
    let recording = owner.listen();
    let unpassed = owner.page.send(&format!(
        "POST /speech/{recording} HTTP/1.1\r\n{}Origin: https://page.test\r\n{}Content-Length: 2\r\n\r\n",
        crate::OWNER,
        cookie()
    ));
    assert_eq!(unpassed.status, "HTTP/1.1 403 Forbidden");
    let other = format!(
        "POST /speech/{recording} HTTP/1.1\r\n{}Origin: https://other.test\r\nSec-Fetch-Site: cross-site\r\n{}Press-Pass: {}\r\nContent-Length: 2\r\n\r\n",
        crate::OWNER,
        cookie(),
        "c".repeat(64)
    );
    assert_eq!(owner.page.send(&other).status, "HTTP/1.1 403 Forbidden");
    assert_eq!(told(&owner.end(recording)).0, 0);
}

/// Breaks: take a piece with half a sample, or one larger than a piece may be.
#[test]
fn a_piece_is_whole_samples_and_no_larger_than_a_piece_may_be() {
    let microphone = Microphone::of(true, None);
    let recording = microphone.listen();
    for length in [3, PIECE + 2] {
        let answer = microphone.announce(&format!("/speech/{recording}"), length);
        assert_eq!(answer.status, "HTTP/1.1 400 Bad Request", "{length}");
    }
    assert_eq!(told(&microphone.end(recording)).0, 0);
}

/// Break: count no sound, and an eleventh minute reaches the program.
#[test]
fn a_recording_takes_ten_minutes_of_sound_and_no_more() {
    let microphone = Microphone::of(true, None);
    let recording = microphone.listen();
    let most = 16_000 * 2 * 600;
    let piece = "c".repeat(PIECE);
    let mut sent = 0;
    while sent + PIECE <= most {
        assert_eq!(
            microphone.send(&format!("/speech/{recording}"), &piece).status,
            "HTTP/1.1 204 No Content"
        );
        sent += PIECE;
    }
    let last = microphone.send(&format!("/speech/{recording}"), &"c".repeat(most - sent));
    assert_eq!(last.status, "HTTP/1.1 204 No Content");
    let past = microphone.send(&format!("/speech/{recording}"), "ab");
    assert_eq!(past.status, "HTTP/1.1 400 Bad Request");
    assert_eq!(told(&microphone.end(recording)).0, most);
}

/// Break: start the program without comparing its sum.
#[test]
fn a_program_whose_bytes_changed_is_never_started() {
    let other = Sum::from([7; 32]);
    let microphone = Microphone::of(true, Some(other));
    assert_eq!(microphone.send("/speech", "").status, "HTTP/1.1 502 Bad Gateway");
    assert!(!microphone.ran());
}

/// Breaks: keep a stopped recording, and its end still answers; or let a new recording leave the earlier one held.
#[test]
fn a_recording_stopped_or_followed_by_another_is_gone() {
    let microphone = Microphone::of(true, None);
    let stopped = microphone.listen();
    assert_eq!(
        microphone.send(&format!("/speech/{stopped}/stop"), "").status,
        "HTTP/1.1 204 No Content"
    );
    assert_eq!(
        microphone.send(&format!("/speech/{stopped}/end"), "").status,
        "HTTP/1.1 404 Not Found"
    );
    let first = microphone.listen();
    let second = microphone.listen();
    assert_eq!(
        microphone.send(&format!("/speech/{first}"), "ab").status,
        "HTTP/1.1 404 Not Found"
    );
    assert_eq!(told(&microphone.end(second)).0, 0);
}

/// Break: serve the routes without a program, and a page without one starts nothing.
#[test]
fn a_page_without_a_program_has_no_microphone() {
    let page = Page::serving(Way::Inside, None, Company::default(), None);
    let answer = page.post(
        "/speech",
        &format!("{}Press-Pass: {}\r\n", cookie(), "c".repeat(64)),
        "",
    );
    assert_eq!(answer.status, "HTTP/1.1 404 Not Found");
}
