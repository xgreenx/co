//! The page's microphone: the owner's recording goes to the speech program in its sandbox, and its text comes back.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Way,
    attached::Sum,
    daemon::Reply,
};
use co_messages::word::SpeakerRoute;
use co_page::follow::{
    FollowRoute,
    Followed,
};
use co_shown::Speech;
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::TempDir;

use crate::{
    Answered,
    Company,
    Page,
    cookie,
    marks,
};

/// A stand-in for the speech program: it leaves a mark beside its model that it ran, then prints how many bytes it
/// heard, its temporary folder, its home where it has one, and the file it runs from.
const COUNTS: &str = "#!/bin/sh\n\
    /usr/bin/touch \"$1.ran\"\n\
    heard=$(/usr/bin/wc -c | /usr/bin/tr -d ' ')\n\
    printf '%s %s %s %s\\n' \"$heard\" \"$TMPDIR\" \"${HOME-none}\" \"$0\"\n";
/// A stand-in that never reads its sound.
const DEAF: &str = "#!/bin/sh\nexec /bin/sleep 60\n";
/// A stand-in that writes into the pipe beside its model once its sound has ended.
const CLOSES: &str =
    "#!/bin/sh\n/usr/bin/wc -c > /dev/null\necho closed > \"$1.closed\"\n";
/// The sandbox the stand-in runs in: like the real program's, it starts no program but `SELF`, which the sandbox
/// matches by its resolved path, and the system's tools the stand-in uses.
const OPEN: &str = "(version 1)\n(allow default)\n(deny process-exec)\n\
    (allow process-exec (literal (param \"SELF\")) (subpath \"/bin\") (subpath \"/usr/bin\"))\n";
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
    /// A page whose daemon answers `owner` to each pass, with the stand-in that counts.
    fn of(owner: bool) -> Microphone {
        Microphone::with(owner, COUNTS, None, None, Speech::IDLE)
    }

    /// A page whose daemon answers `owner` to each pass, and whose settings name `program` and the open sandbox by
    /// `sum` and `sandbox_sum`, each by its own sum where none is given, and a recording's sound ends after `idle`
    /// without a piece.
    fn with(
        owner: bool,
        program: &str,
        sum: Option<Sum>,
        sandbox_sum: Option<Sum>,
        idle: Duration,
    ) -> Microphone {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("speech");
        fs::write(&path, program).expect("the program");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("it runs");
        let sandbox = folder.path().join("speech.sb");
        fs::write(&sandbox, OPEN).expect("the sandbox");
        let of = |bytes: &str| Sum::from(<[u8; 32]>::from(Sha256::digest(bytes)));
        let speech = Speech {
            program: path,
            sum: sum.unwrap_or_else(|| of(program)),
            model: folder.path().join("model"),
            sandbox,
            sandbox_sum: sandbox_sum.unwrap_or_else(|| of(OPEN)),
            idle,
        };
        let company = Company::default()
            .replies::<SpeakerRoute>(&Reply::Answer(owner))
            .replies::<FollowRoute>(&Reply::Answer(Followed::Marks(marks(1))));
        let page = Page::serving(Way::Inside, None, company, Some(speech));
        Microphone { page, folder }
    }

    fn ran(&self) -> bool {
        self.folder.path().join("model.ran").exists()
    }

    /// What a page of this site with the owner's pass gets for `body` at `path`.
    fn send(&self, path: &str, body: &str) -> Answered {
        self.page.post(
            path,
            &format!("{}Press-Pass: {}\r\n", cookie(), "c".repeat(64)),
            body,
        )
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
        serde_json::from_str::<Spoken>(&answer.body)
            .expect("a text")
            .text
    }
}

/// What the stand-in printed.
struct Told {
    heard: usize,
    folder: PathBuf,
    home: String,
    runs_from: PathBuf,
}

fn told(text: &str) -> Told {
    let mut words = text.split(' ');
    let mut next = || words.next().expect("a word").to_owned();
    Told {
        heard: next().parse().expect("a count"),
        folder: PathBuf::from(next()),
        home: next(),
        runs_from: PathBuf::from(next()),
    }
}

/// Break: tell it always, or never.
#[test]
fn a_page_hears_that_no_speech_program_is_here() {
    let company = Company::default()
        .replies::<FollowRoute>(&Reply::Answer(Followed::Marks(marks(1))));
    let without = Page::serving(Way::Inside, None, company, None);
    let answer = without.get("/answers/page.follow");
    assert_eq!(answer.status, "HTTP/1.1 200 OK");
    assert_eq!(answer.headers["Speech"], "none");
    let with = Microphone::of(true);
    let answer = with.page.get("/answers/page.follow");
    assert_eq!(answer.status, "HTTP/1.1 200 OK");
    assert!(!answer.headers.contains_key("Speech"));
}

/// Breaks: leave the sound open at the end, and the program waits for more; give the program the server's environment,
/// and it has a home; keep its folder, which then stays; or start the file the settings name, which may have changed
/// since it was hashed.
#[test]
fn a_recording_reaches_the_program_whole_and_leaves_no_folder() {
    let microphone = Microphone::of(true);
    let recording = microphone.listen();
    for piece in ["ab", &"c".repeat(PIECE)] {
        let answer = microphone.send(&format!("/speech/{recording}"), piece);
        assert_eq!(answer.status, "HTTP/1.1 204 No Content");
    }
    let told = told(&microphone.end(recording));
    assert_eq!((told.heard, told.home.as_str()), (PIECE + 2, "none"));
    assert!(
        told.folder.starts_with(
            std::env::temp_dir()
                .canonicalize()
                .expect("the temporary folder")
        ),
        "{}",
        told.folder.display()
    );
    assert!(
        told.runs_from.starts_with(&told.folder),
        "{}",
        told.runs_from.display()
    );
    assert!(
        !Path::new(&told.folder).exists(),
        "{}",
        told.folder.display()
    );
}

/// Breaks: skip the daemon's word on the pass, ask it only at the start, or hear a page of another site.
#[test]
fn only_a_browser_with_the_owner_s_pass_is_heard() {
    let stranger = Microphone::of(false);
    assert_eq!(
        stranger.send("/speech", "").status,
        "HTTP/1.1 403 Forbidden"
    );
    assert!(!stranger.ran());
    let owner = Microphone::of(true);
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
    assert_eq!(told(&owner.end(recording)).heard, 0);
}

/// Breaks: take a piece with half a sample, or one larger than a piece may be.
#[test]
fn a_piece_is_whole_samples_and_no_larger_than_a_piece_may_be() {
    let microphone = Microphone::of(true);
    let recording = microphone.listen();
    for length in [3, PIECE + 2] {
        let answer = microphone.announce(&format!("/speech/{recording}"), length);
        assert_eq!(answer.status, "HTTP/1.1 400 Bad Request", "{length}");
    }
    assert_eq!(told(&microphone.end(recording)).heard, 0);
}

/// Break: count no sound, and an eleventh minute reaches the program.
#[test]
fn a_recording_takes_ten_minutes_of_sound_and_no_more() {
    let microphone = Microphone::of(true);
    let recording = microphone.listen();
    let most = 16_000 * 2 * 600;
    let piece = "c".repeat(PIECE);
    let mut sent = 0;
    while sent + PIECE <= most {
        assert_eq!(
            microphone
                .send(&format!("/speech/{recording}"), &piece)
                .status,
            "HTTP/1.1 204 No Content"
        );
        sent += PIECE;
    }
    let last = microphone.send(&format!("/speech/{recording}"), &"c".repeat(most - sent));
    assert_eq!(last.status, "HTTP/1.1 204 No Content");
    let past = microphone.send(&format!("/speech/{recording}"), "ab");
    assert_eq!(past.status, "HTTP/1.1 400 Bad Request");
    assert_eq!(told(&microphone.end(recording)).heard, most);
}

/// Breaks: start the program without comparing its sum, or run it under a profile whose sum nobody compared.
#[test]
fn a_program_or_sandbox_whose_bytes_changed_is_never_started() {
    let other = Sum::from([7; 32]);
    for microphone in [
        Microphone::with(true, COUNTS, Some(other.clone()), None, Speech::IDLE),
        Microphone::with(true, COUNTS, None, Some(other), Speech::IDLE),
    ] {
        assert_eq!(
            microphone.send("/speech", "").status,
            "HTTP/1.1 502 Bad Gateway"
        );
        assert!(!microphone.ran());
    }
}

/// Breaks: write each piece into the program's input while the recording is held, and once its pipe is full the next
/// recording waits for good; or let a piece wait for room after its recording ended.
#[test]
fn a_program_that_stops_reading_holds_nobody_up() {
    let microphone = Arc::new(Microphone::with(true, DEAF, None, None, Speech::IDLE));
    let recording = microphone.listen();
    let (taken, takes) = mpsc::channel();
    let sends = Arc::clone(&microphone);
    let sending = thread::spawn(move || {
        let piece = "c".repeat(PIECE);
        loop {
            let status = sends.send(&format!("/speech/{recording}"), &piece).status;
            if status != "HTTP/1.1 204 No Content" || taken.send(()).is_err() {
                break status;
            }
        }
    });
    // A piece that waits for room announces nothing: once none is taken for two seconds, the sender waits, its queue
    // and the program's pipe full.
    while takes.recv_timeout(Duration::from_secs(2)).is_ok() {}
    let (listened, listens) = mpsc::channel();
    let listens_too = Arc::clone(&microphone);
    thread::spawn(move || listened.send(listens_too.listen()));
    let next = listens
        .recv_timeout(Duration::from_secs(30))
        .expect("a new recording while a piece waits");
    drop(takes);
    assert_ne!(
        sending.join().expect("the sender ends"),
        "HTTP/1.1 204 No Content"
    );
    assert_eq!(
        microphone.send(&format!("/speech/{next}/stop"), "").status,
        "HTTP/1.1 204 No Content"
    );
}

/// Break: write the pieces as they come with no limit, and a recording nobody ends keeps its program until the next.
#[test]
fn a_recording_nobody_ends_closes_its_sound_once_no_piece_came_for_a_while() {
    let microphone =
        Microphone::with(true, CLOSES, None, None, Duration::from_millis(500));
    let pipe = microphone.folder.path().join("model.closed");
    let made = Command::new("/usr/bin/mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let recording = microphone.listen();
    let answer = microphone.send(&format!("/speech/{recording}"), "ab");
    assert_eq!(answer.status, "HTTP/1.1 204 No Content");
    let (said, heard) = mpsc::channel();
    thread::spawn(move || drop(said.send(fs::read_to_string(&pipe))));

    // The stand-in writes only once its input closes, and no request here ends the recording.
    let closed = heard
        .recv_timeout(Duration::from_secs(20))
        .expect("the sound ended");
    assert_eq!(closed.expect("the line"), "closed\n");
}

/// Breaks: keep a stopped recording, and its end still answers; or let a new recording leave the earlier one held.
#[test]
fn a_recording_stopped_or_followed_by_another_is_gone() {
    let microphone = Microphone::of(true);
    let stopped = microphone.listen();
    assert_eq!(
        microphone
            .send(&format!("/speech/{stopped}/stop"), "")
            .status,
        "HTTP/1.1 204 No Content"
    );
    assert_eq!(
        microphone
            .send(&format!("/speech/{stopped}/end"), "")
            .status,
        "HTTP/1.1 404 Not Found"
    );
    let first = microphone.listen();
    let second = microphone.listen();
    assert_eq!(
        microphone.send(&format!("/speech/{first}"), "ab").status,
        "HTTP/1.1 404 Not Found"
    );
    assert_eq!(told(&microphone.end(second)).heard, 0);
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
