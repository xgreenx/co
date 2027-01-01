//! A company whose members each have a transcript in a project folder of their own, written as Claude Code writes
//! them, and the cuts read from them.

use std::{
    collections::{
        BTreeSet,
        HashMap,
        hash_map::DefaultHasher,
    },
    fmt::Write as _,
    fs::{
        self,
        File,
        OpenOptions,
        Permissions,
    },
    hash::{
        Hash,
        Hasher,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{
        Duration,
        SystemTime,
    },
};

use jiff::Timestamp;
use tempfile::TempDir;

use co_core::company::OWNER;
use co_session::{
    conversation::Reads,
    cuts::{
        Staff,
        Stopped,
    },
    mark::{
        Mark,
        Marked,
    },
    session::SessionId,
    transcript::Transcript,
};

use crate::asked::{
    CO,
    Fields,
    Shape,
};

/// 2026-11-25 13:50 UTC, ten minutes before co began reading transcripts for cuts.
const START: i64 = 1_795_614_600;
/// 2026-11-25 14:05 UTC, in seconds after `START`.
pub(crate) const T: f64 = 900.0;
/// `T` as a stop names it.
pub(crate) const LINE: &str = "2026-11-25 14:05 UTC";
/// What a member that goes on reads last.
pub(crate) const LOOK: &str = "Look first at what the cut calls left behind, then go on.";
/// Nine developers on the staff.
pub(crate) const NINE: [&str; 9] = [
    "dev-1", "dev-2", "dev-3", "dev-4", "dev-5", "dev-6", "dev-7", "dev-8", "dev-9",
];
/// A day after `T`, when every marker of the tests has settled.
pub(crate) const LATER: f64 = T + 86_400.0;

/// A uuid named by a text, the same for the same text.
pub(crate) fn uid(name: &str) -> String {
    let mut hex = String::new();
    for round in 0u8..2 {
        let mut hasher = DefaultHasher::new();
        (round, name).hash(&mut hasher);
        write!(hex, "{:016x}", hasher.finish()).expect("a hex digit");
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// The time `after` seconds from `START`, as Claude Code writes it.
pub(crate) fn at(after: f64) -> String {
    when(after).strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// The time `after` seconds from `START`.
pub(crate) fn when(after: f64) -> Timestamp {
    Timestamp::from_millisecond(START * 1000 + (after * 1000.0).round() as i64)
        .expect("a time")
}

/// The instant `after` seconds from `START`.
pub(crate) fn instant(after: f64) -> SystemTime {
    SystemTime::from(when(after))
}

impl Fields {
    /// A cut marker, `after` seconds from `START`, saying `words`.
    pub(crate) fn marker(name: &str, after: f64, words: &str) -> Self {
        Self {
            uuid: Shape::text(&uid(name)),
            timestamp: Shape::text(&at(after)),
            is_sidechain: Shape::Flag(false),
            ..Self::user(Shape::blocks(words))
        }
    }

    /// The marker Claude Code writes when a turn is cut.
    pub(crate) fn cut(name: &str, after: f64) -> Self {
        Self::marker(name, after, "[Request interrupted by user]")
    }

    /// A prompt from origin `kind`, `after` seconds from `START`; with no kind, one whose origin is null.
    pub(crate) fn said(name: &str, words: Shape, after: f64, kind: Option<&str>) -> Self {
        Self {
            uuid: Shape::text(&uid(name)),
            timestamp: Shape::text(&at(after)),
            is_sidechain: Shape::Flag(false),
            origin: kind.map_or(Shape::Null, |kind| Shape::origin(Shape::text(kind))),
            ..Self::user(words)
        }
    }

    /// A person's prompt.
    pub(crate) fn typed(name: &str, words: &str, after: f64) -> Self {
        Self::said(name, Shape::text(words), after, Some("human"))
    }

    /// A peer's prompt.
    pub(crate) fn peer(name: &str, after: f64) -> Self {
        Self::said(name, Shape::text("y"), after, Some("peer"))
    }

    /// A prompt queued while a turn ran, from origin `kind`.
    pub(crate) fn queued_at(
        name: &str,
        words: &str,
        after: f64,
        kind: Option<&str>,
    ) -> Self {
        let queued = Fields {
            kind: Shape::text("queued_command"),
            prompt: Shape::text(words),
            origin: kind.map_or(Shape::Absent, |kind| Shape::origin(Shape::text(kind))),
            ..Fields::default()
        };
        Self {
            kind: Shape::text("attachment"),
            uuid: Shape::text(&uid(name)),
            timestamp: Shape::text(&at(after)),
            is_sidechain: Shape::Flag(false),
            attachment: Shape::object(queued),
            ..Self::default()
        }
    }

    /// The line as written.
    pub(crate) fn written(&self) -> String {
        String::from(self)
    }
}

/// Nine developers, a reviewer, the manager and a developer off the staff, each with a transcript of its own.
pub(crate) struct Company {
    folder: TempDir,
    sessions: HashMap<String, SessionId>,
}

impl Company {
    /// The members a cut of the staff is counted over.
    const COUNTED: [&str; 11] = [
        "dev-1", "dev-2", "dev-3", "dev-4", "dev-5", "dev-6", "dev-7", "dev-8", "dev-9",
        "rev-9", "manager",
    ];

    pub(crate) fn new() -> Self {
        let mut company = Self {
            folder: tempfile::tempdir().expect("a projects folder"),
            sessions: HashMap::new(),
        };
        for member in Self::COUNTED.iter().chain(&["developer"]) {
            company.runs_in(member, &format!("c-{member}"));
            company.say(member, &[Self::first(member)]);
        }
        company
    }

    /// The entry a member's first conversation starts with.
    fn first(member: &str) -> Fields {
        Fields::said(
            &format!("{member} first"),
            Shape::text("start"),
            0.0,
            Some("peer"),
        )
    }

    /// The member's current Claude session is the conversation named `conversation`.
    pub(crate) fn runs_in(&mut self, member: &str, conversation: &str) {
        let id = uid(conversation).parse().expect("a session id");
        self.sessions.insert(member.to_owned(), id);
    }

    /// The member's project folder.
    fn folder(&self, member: &str) -> PathBuf {
        let folder = self.folder.path().join(format!("-work-{member}"));
        fs::create_dir_all(&folder).expect("a project folder");
        folder
    }

    /// The transcript of the member's conversation named `conversation`.
    pub(crate) fn conversation(&self, member: &str, conversation: &str) -> PathBuf {
        self.folder(member)
            .join(format!("{}.jsonl", uid(conversation)))
    }

    /// The member's current transcript.
    pub(crate) fn path(&self, member: &str) -> PathBuf {
        self.folder(member).join(self.sessions[member].file_name())
    }

    /// Appends the lines to the member's current conversation.
    pub(crate) fn say(&self, member: &str, lines: &[Fields]) {
        self.write(&self.path(member), lines, "");
    }

    /// Appends text as written, ended or not, to the member's current conversation.
    pub(crate) fn raw(&self, member: &str, raw: &str) {
        self.write(&self.path(member), &[], raw);
    }

    /// Appends the lines, then `raw`, to a transcript.
    pub(crate) fn write(&self, path: &PathBuf, lines: &[Fields], raw: &str) {
        let mut text = String::new();
        for line in lines {
            text.push_str(&line.written());
            text.push('\n');
        }
        text.push_str(raw);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("a transcript");
        file.write_all(text.as_bytes()).expect("a write");
    }

    /// Sets the projects folder's mode: 0o000 makes it one no listing opens.
    pub(crate) fn projects_mode(&self, mode: u32) {
        fs::set_permissions(self.folder.path(), Permissions::from_mode(mode))
            .expect("the projects folder's mode");
    }

    /// Makes every transcript of every member one no read opens.
    pub(crate) fn unreadable(&self) {
        for folder in fs::read_dir(self.folder.path()).expect("the projects folder") {
            for transcript in fs::read_dir(folder.expect("a project folder").path())
                .expect("a project folder")
            {
                let path = transcript.expect("a transcript").path();
                fs::set_permissions(&path, Permissions::from_mode(0o000))
                    .expect("a transcript no read opens");
            }
        }
    }

    /// Replaces each text in a transcript with another of its length in place, so the file keeps its inode and length.
    /// The rewrite is a second past the write before it: Linux dates a file by a clock that moves every few milliseconds.
    pub(crate) fn rewrite(&self, path: &PathBuf, swaps: &[(String, String)]) {
        let mut text = fs::read_to_string(path).expect("a transcript");
        for (old, new) in swaps {
            assert!(
                text.contains(old.as_str()) && old.len() == new.len(),
                "a text to swap"
            );
            text = text.replace(old.as_str(), new);
        }
        let written = fs::metadata(path)
            .and_then(|file| file.modified())
            .expect("its time");
        fs::write(path, text).expect("a rewritten transcript");
        File::options()
            .append(true)
            .open(path)
            .and_then(|file| file.set_modified(written + Duration::from_secs(1)))
            .expect("its later time");
    }

    /// The member's new conversation, which the app starts with the old one's first entry, then `lines`.
    pub(crate) fn restart(&mut self, member: &str, lines: &[Fields]) {
        let conversation = format!("c-{member}-2");
        let mut all = vec![Self::first(member)];
        all.extend_from_slice(lines);
        self.write(&self.conversation(member, &conversation), &all, "");
        self.runs_in(member, &conversation);
    }

    /// Markers in each member's conversation, `step` seconds apart from `after` on.
    pub(crate) fn cut_at(&self, names: &[&str], after: f64, step: f64) {
        for (n, name) in names.iter().enumerate() {
            self.say(
                name,
                &[Fields::cut(
                    &format!("{name} {after}"),
                    after + n as f64 * step,
                )],
            );
        }
    }

    /// Markers in each member's conversation at `T`, 10 ms apart.
    pub(crate) fn cut(&self, names: &[&str]) {
        self.cut_at(names, T, 0.01);
    }

    /// A person's stop of one member at `after`.
    pub(crate) fn stop(&self, member: &str, after: f64) {
        self.cut_at(&[member], after, 0.0);
    }

    /// Sets a transcript's last write `after` seconds from `START`.
    pub(crate) fn touch(path: &PathBuf, after: f64) {
        let file = File::options()
            .write(true)
            .open(path)
            .expect("a transcript");
        file.set_modified(instant(after)).expect("a write time");
    }

    /// The staff, with each member's stop lifted at the given times.
    pub(crate) fn staff(&self, lifted: &[(&str, SystemTime)]) -> Staff {
        Staff {
            projects: self.folder.path().to_owned(),
            sessions: self.sessions.clone(),
            counted: Self::COUNTED
                .iter()
                .map(|member| (*member).to_owned())
                .collect::<BTreeSet<_>>(),
            lifted: lifted
                .iter()
                .map(|(member, at)| ((*member).to_owned(), *at))
                .collect(),
            co: CO.to_owned(),
        }
    }

    /// The member's stop that stands a day after `T`, with no lift.
    pub(crate) fn stopped(&self, member: &str) -> Option<Stopped> {
        self.staff(&[])
            .at(instant(LATER), &Reads::default())
            .stopped(member)
    }

    /// Whether the member goes on a day after `T`, and what it reads, with these lifts.
    pub(crate) fn judged_lifted(
        &self,
        member: &str,
        lifted: &[(&str, SystemTime)],
    ) -> (bool, String) {
        let verdict = self
            .staff(lifted)
            .at(instant(LATER), &Reads::default())
            .judge(member, str::to_owned);
        (verdict.on, verdict.line)
    }

    /// Whether the member goes on a day after `T`, and what it reads.
    pub(crate) fn judged(&self, member: &str) -> (bool, String) {
        self.judged_lifted(member, &[])
    }

    /// The member's stop stands at `when`, with `others`.
    pub(crate) fn assert_stops(&self, member: &str, when: &str, others: &str) {
        assert_eq!(
            self.judged(member),
            (
                false,
                format!("a stop of yours at {when} stands ({others}): wait for {OWNER}")
            ),
        );
    }

    /// The member goes on with a cut of the staff.
    pub(crate) fn assert_goes_on(&self, member: &str) {
        let (on, line) = self.judged(member);
        assert!(on && line.starts_with("cut at 14:"), "{line}");
    }

    /// The member's stop stands, as `stopped` says, from `at` seconds after `START`.
    pub(crate) fn stands_from(stop: Option<Stopped>) -> Option<SystemTime> {
        match stop? {
            Stopped::By { at, .. } => Some(at),
            Stopped::Unread { at, .. } => at,
        }
    }

    /// The marks the member's conversations hold.
    pub(crate) fn marks(&self, member: &str) -> Vec<Mark> {
        Transcript::at(self.path(member))
            .marks(CO, &Reads::default(), instant(LATER))
            .expect("readable marks")
    }

    /// The names of the marks the member's conversations hold.
    pub(crate) fn names(&self, member: &str) -> Vec<String> {
        self.marks(member).iter().map(Named::name).collect()
    }

    /// Seconds as a duration.
    pub(crate) fn seconds(seconds: f64) -> Duration {
        Duration::from_secs_f64(seconds)
    }
}

/// What a test calls a mark: a cut by its id, a line that does not parse by its offset.
pub(crate) trait Named {
    /// The mark's name.
    fn name(&self) -> String;
}

impl Named for Mark {
    fn name(&self) -> String {
        match self {
            Mark::Cut(cut) => cut.uuid.clone(),
            Mark::Unparsed(unparsed) => format!("unparsed at {}", unparsed.offset),
        }
    }
}

/// The names of the marks a pass read.
pub(crate) trait Names {
    /// Each mark's name, its unfinished last line's included.
    fn names(&self) -> Vec<String>;
}

impl Names for Marked {
    fn names(&self) -> Vec<String> {
        self.marks().map(Named::name).collect()
    }
}
