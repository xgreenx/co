//! `co code --history <what>`: the commits that changed a function, a file, a folder or a text.

use std::{
    fmt::Write as _,
    ops::Range,
    path::Path,
};

use co_callers::{
    Listed,
    Meant,
};
use co_core::{
    Done,
    Refusal,
    Sha,
    ShortSha as _,
    SteadyGit,
};

use super::{
    Asked,
    CodeArgs,
    Indexed,
    LINE,
    here,
    tree::{
        Choice,
        Source,
        Tree,
        Within,
    },
};

/// The most commits that one answer tells of.
const COMMITS: usize = 20;
/// The most items of one name whose history is told.
const ITEMS: usize = 3;
/// The most lines of a commit's message.
const MESSAGE: usize = 12;
/// The most lines that a commit changed there: fewer where all of these have no room.
const CHANGED: [usize; 3] = [30, 6, 0];
/// The most files that git is asked about at once.
const FILES: usize = 2_000;
/// How git tells a commit: each part between signs that no text holds.
const FORM: &str = "--format=%x01%H%x00%cs%x00%B%x02";
/// The lines of a message that say who sent it, and nothing of the change.
const SENT_BY: [&str; 3] = ["Signed-off-by:", "Co-authored-by:", "Assisted-by:"];

/// What has a history.
enum Subject {
    /// Lines of a file, and those that they were before.
    Lines(String, Range<u32>),
    /// A file by its path, under its earlier names too.
    File(String),
    /// All below a folder.
    Folder(String),
    /// A text, sign for sign.
    Text,
}

impl Subject {
    /// What it is, as a sentence names it behind `commits that`.
    fn told(&self, place: &str) -> String {
        match self {
            Subject::Lines(file, lines) => {
                format!("changed {}", Asked::written(file, lines).escape_debug())
            }
            Subject::File(path) => format!("changed the file {}", path.escape_debug()),
            Subject::Folder(path) => {
                format!("changed the folder {}", path.escape_debug())
            }
            Subject::Text => format!("add or remove this text{place}"),
        }
    }
}

/// One question about history, as somebody asked it.
struct Question<'q> {
    what: &'q str,
    /// The commit up to which it is asked.
    at: &'q Sha,
    within: Option<&'q Within>,
    /// Whether it is looked for as a text, whatever else it is.
    is_text: bool,
}

/// A commit of a history.
struct Commit {
    id: Sha,
    date: String,
    message: String,
    changes: Vec<Change>,
}

/// What a commit changed in one file.
#[derive(Default)]
struct Change {
    file: String,
    /// The lines that went and came, each behind its `-` or `+`.
    lines: Vec<String>,
}

/// The answers to all questions about history.
#[derive(Default)]
pub(crate) struct Histories {
    pub(crate) text: String,
    /// Whether one of them has a commit.
    pub(crate) is_found: bool,
}

impl Indexed {
    /// The history of all that `asked` names for it, up to the commit that is read, within `room` bytes. A question that git does
    /// not answer says so, and the others have their answers.
    pub(crate) fn histories(
        &self,
        asked: &CodeArgs,
        room: usize,
    ) -> Result<Histories, Refusal> {
        let Tree::Commit(at) = &self.tree else {
            return Err(Refusal::new(
                "co code: a history is of commits, and not of a folder".to_owned(),
            ));
        };
        let runner = SteadyGit::default();
        let mut source = self.source(&runner)?;
        let within = source.within(&asked.places, &here()?)?;
        let mut told = Histories::default();
        for (nth, what) in asked.history.iter().enumerate() {
            let question = Question {
                what,
                at,
                within: within.as_ref(),
                is_text: asked.text,
            };
            // What one leaves goes to the next.
            let left = room.saturating_sub(told.text.len());
            let share = left / (asked.history.len() - nth);
            match self.history(&mut source, &question, share) {
                Ok(one) => {
                    told.text += &one.text;
                    told.is_found |= one.is_found;
                }
                Err(error) => {
                    writeln!(
                        told.text,
                        "\n## History of `{what}`\nIt is not told: {error}"
                    )
                    .ok();
                }
            }
        }
        Ok(told)
    }

    fn history(
        &self,
        source: &mut Source<'_>,
        question: &Question<'_>,
        room: usize,
    ) -> Result<Histories, Refusal> {
        let what = question.what;
        let subjects = match question.is_text {
            true => vec![Subject::Text],
            false => self.subjects(source, question)?,
        };
        let mut told = Histories::default();
        if subjects.is_empty() {
            writeln!(
                told.text,
                "\n## History of `{what}`\nMore than {ITEMS} have that name: ask for one by more of it, or by its file and line."
            )
            .ok();
        }
        for (nth, subject) in subjects.iter().enumerate() {
            let left = room.saturating_sub(told.text.len());
            let share = left / (subjects.len() - nth);
            let one = self.commits(source, (question, subject), share)?;
            told.text += &one.text;
            told.is_found |= one.is_found;
        }
        Ok(told)
    }

    /// What the word means: a file, an item, a folder, else a text; none where it means too many.
    fn subjects(
        &self,
        source: &mut Source<'_>,
        question: &Question<'_>,
    ) -> Result<Vec<Subject>, Refusal> {
        let word = question.what;
        let from = here()?;
        let folder = |source: &Source<'_>| -> Result<_, Refusal> {
            let folder = source.folder(word, &from)?;
            Ok(folder.map(|folder| vec![Subject::Folder(folder.path)]))
        };
        if word.ends_with('/')
            && let Some(folder) = folder(source)?
        {
            return Ok(folder);
        }
        let item = |item: &Listed| {
            let own = self.index.alone(item).reaches.changed.into_iter().next();
            let lines = own.map_or(item.at.line..item.at.line + 1, |own| own.body);
            Subject::Lines(item.at.file.clone(), lines)
        };
        match self.meant(word, question.within) {
            Meant::One(one, _) => return Ok(vec![item(&one)]),
            Meant::Several(all) if all.len() > ITEMS => return Ok(Vec::new()),
            Meant::Several(all) => return Ok(all.iter().map(item).collect()),
            Meant::File(file, _) => return Ok(vec![Subject::File(file)]),
            Meant::Files(files) if files.len() > ITEMS => return Ok(Vec::new()),
            Meant::Files(files) => {
                return Ok(files.into_iter().map(Subject::File).collect());
            }
            Meant::Nothing => {}
        }
        if let Some((path, lines)) = word.rsplit_once(':')
            && let Some(lines) = Asked::of(lines)
            && let Some(file) = self.file_at(source, path)?
        {
            return Ok(vec![match lines {
                Asked::Line(line) => Subject::Lines(file, line..line + 1),
                Asked::Lines(lines) => Subject::Lines(file, lines),
                Asked::File => Subject::File(file),
            }]);
        }
        if let Some(file) = self.file_at(source, word)? {
            return Ok(vec![Subject::File(file)]);
        }
        if let Some(folder) = folder(source)? {
            return Ok(folder);
        }
        // A path that is gone has its history still.
        let is_path = word.contains(['/', '.']) && !word.contains(char::is_whitespace);
        if is_path && let Some(path) = self.gone(source, (question, &from))? {
            return Ok(vec![Subject::File(path)]);
        }
        Ok(vec![Subject::Text])
    }

    /// The path that `word` names in the folder `from`, else at the top, where an earlier commit had something there.
    fn gone(
        &self,
        source: &Source<'_>,
        (question, from): (&Question<'_>, &Path),
    ) -> Result<Option<String>, Refusal> {
        for path in source.places(question.what, from) {
            let asked = ["--literal-pathspecs", "log", "-n1", "--format=%H"];
            let of = [question.at.as_str(), "--", &path];
            let done = source.asks(&[&asked[..], &of].concat());
            let done = done.and_then(Done::checked).map_err(Refusal::of)?;
            if !done.stdout.trim_ascii().is_empty() {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// The commits that changed `subject`, the newest first, as many as have room.
    fn commits(
        &self,
        source: &Source<'_>,
        (question, subject): (&Question<'_>, &Subject),
        room: usize,
    ) -> Result<Histories, Refusal> {
        let Question {
            what, at, within, ..
        } = question;
        let place = within.map(Within::told).unwrap_or_default();
        let mut text = format!(
            "\n## History of `{what}`\nThe commits up to {} that {}:\n",
            at.short_sha(),
            subject.told(&place)
        );
        let files = within
            .map(|within| &within.files)
            .filter(|_| matches!(subject, Subject::Text));
        if files.is_some_and(|files| files.len() > FILES) {
            writeln!(
                text,
                "Not looked for: more than {FILES} files lie there. Name fewer by `--in`."
            )
            .ok();
            return Ok(Histories {
                text,
                is_found: false,
            });
        }
        let most = (COMMITS + 1).to_string();
        let lines;
        let searched;
        let mut asked = vec![
            "--literal-pathspecs",
            "log",
            "--no-color",
            "--no-ext-diff",
            "-n",
            &most,
            FORM,
        ];
        match subject {
            Subject::Lines(file, of) => {
                lines = format!(
                    "-L{},{}:{file}",
                    of.start,
                    of.end.saturating_sub(1).max(of.start)
                );
                asked.extend(["-U0", &lines, at.as_str()]);
            }
            Subject::File(path) => {
                asked.extend(["-p", "-U0", "--follow", at.as_str(), "--", path]);
            }
            Subject::Folder(path) => {
                asked.extend(["--numstat", at.as_str(), "--"]);
                asked.push(if path == "./" { "." } else { path });
            }
            Subject::Text => {
                searched = format!("-S{what}");
                asked.extend(["-p", "-U0", &searched, at.as_str(), "--"]);
                asked.extend(files.into_iter().flatten().map(String::as_str));
            }
        }
        let done = source.asks(&asked).and_then(Done::checked);
        let told = done.map_err(Refusal::of)?.stdout;
        let told = String::from_utf8_lossy(&told);
        let holds = matches!(subject, Subject::Text).then_some(*what);
        let commits: Vec<Commit> = told
            .split('\u{1}')
            .filter_map(|one| Commit::read(one, holds))
            .collect();
        if commits.is_empty() {
            let is_pattern =
                matches!(subject, Subject::Text) && Choice::loose(what).is_pattern();
            let reads = match is_pattern {
                true => " A history looks for a text sign for sign, and as no pattern.",
                false => "",
            };
            writeln!(text, "None.{reads}{}", self.begins_late(source)?).ok();
            return Ok(Histories {
                text,
                is_found: false,
            });
        }
        let next = |commit: &Commit| {
            format!(
                "Older ones: `{}` goes on with {}.\n",
                self.goes_on(question, &commit.id),
                commit.id.short_sha()
            )
        };
        let longest = commits.iter().map(|commit| next(commit).len()).max();
        let mut left = room.saturating_sub(text.len() + longest.unwrap_or_default());
        for (nth, commit) in commits.iter().enumerate() {
            let told = |most: &[usize]| {
                let mut forms = most.iter().map(|most| commit.told(*most));
                forms.find(|one| one.len() <= left)
            };
            // The newest one is told wherever it is asked for, by its message at least.
            let one = match nth {
                COMMITS.. => None,
                0 => Some(told(&CHANGED).unwrap_or_else(|| commit.told(0))),
                _ => told(&CHANGED[..2]),
            };
            let Some(one) = one else {
                text += &next(commit);
                return Ok(Histories {
                    text,
                    is_found: true,
                });
            };
            left = left.saturating_sub(one.len());
            text += &one;
        }
        writeln!(text, "These are all.{}", self.begins_late(source)?).ok();
        Ok(Histories {
            text,
            is_found: true,
        })
    }

    /// What is said where the clone holds the newer part of the history alone.
    fn begins_late(&self, source: &Source<'_>) -> Result<&'static str, Refusal> {
        let asked = source.asks(&["rev-parse", "--is-shallow-repository"]);
        let done = asked.and_then(Done::checked).map_err(Refusal::of)?;
        Ok(match done.stdout.trim_ascii() {
            b"true" => {
                " This clone holds the newer part of the history alone, so older ones may be missing: `git fetch --unshallow` \
                 brings them."
            }
            _ => "",
        })
    }

    /// The command that asks the same from the commit `at` on.
    fn goes_on(&self, question: &Question<'_>, at: &Sha) -> String {
        let at = match self.is_named {
            true => format!("{}@{at}", self.repo),
            false => at.short_sha().to_string(),
        };
        let mut command = format!("co code --at {at}");
        if question.is_text {
            command += " --text";
        }
        for place in question.within.iter().flat_map(|within| &within.places) {
            write!(command, " --in {}", super::quoted(place)).ok();
        }
        write!(command, " --history {}", super::quoted(question.what)).ok();
        command
    }
}

impl Commit {
    /// The one that `told` holds, as [`FORM`] has git write it, with what it changed: of a text that is looked for the lines that
    /// `holds` it.
    fn read(told: &str, holds: Option<&str>) -> Option<Commit> {
        let (id, rest) = told.split_once('\0')?;
        let (date, rest) = rest.split_once('\0')?;
        let (message, changed) = rest.split_once('\u{2}')?;
        let mut changes = Change::all(changed);
        if let Some(text) = holds {
            for change in &mut changes {
                change.lines.retain(|line| line.contains(text));
            }
            changes.retain(|change| !change.lines.is_empty());
        }
        Some(Commit {
            id: id.parse().ok()?,
            date: date.to_owned(),
            message: message.trim().to_owned(),
            changes,
        })
    }

    /// Its lines in an answer, with `most` at most of those that it changed.
    fn told(&self, most: usize) -> String {
        let id = self.id.short_sha();
        let is_said = |line: &&str| !SENT_BY.iter().any(|sent| line.starts_with(sent));
        let mut message = self.message.lines().filter(is_said);
        let first = message.next().unwrap_or_default();
        let mut told = format!("- {id} {}: {first}\n", self.date);
        let message: Vec<&str> = message.filter(|line| !line.trim().is_empty()).collect();
        for line in message.iter().take(MESSAGE) {
            writeln!(told, "    {}", line.within_line()).ok();
        }
        let more = message.len().saturating_sub(MESSAGE);
        if more > 0 {
            writeln!(
                told,
                "    [… {more} more lines of its message: `git show -s {id}`]"
            )
            .ok();
        }
        let count: usize = self.changes.iter().map(|change| change.lines.len()).sum();
        let mut left = most;
        for Change { file, lines } in &self.changes {
            if left == 0 {
                break;
            }
            if !file.is_empty() {
                writeln!(told, "  {}:", file.escape_debug()).ok();
            }
            for line in lines.iter().take(left) {
                writeln!(told, "    {}", line.within_line()).ok();
            }
            left = left.saturating_sub(lines.len());
        }
        let more = count.saturating_sub(most);
        if more > 0 {
            writeln!(
                told,
                "    [… {more} more lines of what it changed there: `git show {id}`]"
            )
            .ok();
        }
        told
    }
}

impl Change {
    /// Those that git tells behind a commit: as a patch without lines around it, or a line for each file with its counts.
    fn all(told: &str) -> Vec<Change> {
        let mut all: Vec<Change> = Vec::new();
        let mut before = String::new();
        // The lines of a hunk, which may read as the head of the next file.
        let mut left = 0;
        for line in told.lines() {
            if left > 0 && line.starts_with(['+', '-']) {
                left -= 1;
                if let Some(change) = all.last_mut() {
                    change.lines.push(line.to_owned());
                }
            } else if let Some(path) = line.strip_prefix("--- ") {
                before = path.strip_prefix("a/").unwrap_or(path).to_owned();
            } else if let Some(path) = line.strip_prefix("+++ ") {
                let file = match path {
                    "/dev/null" => before.clone(),
                    path => path.strip_prefix("b/").unwrap_or(path).to_owned(),
                };
                all.push(Change {
                    file,
                    lines: Vec::new(),
                });
            } else if let Some(hunk) = line.strip_prefix("@@ ") {
                left = Change::length(hunk);
            } else if let Some(counts) = Change::counted(line) {
                let last = all.last_mut().filter(|last| last.file.is_empty());
                match last {
                    Some(last) => last.lines.push(counts),
                    None => all.push(Change {
                        file: String::new(),
                        lines: vec![counts],
                    }),
                }
            }
        }
        all
    }

    /// How many lines the hunk has whose head goes on with `hunk`, as `-3,2 +4 @@`.
    fn length(hunk: &str) -> usize {
        let parts = hunk.split(' ').take(2);
        let counts = parts.map(|part| match part.split_once(',') {
            Some((_, count)) => count.parse().unwrap_or(0),
            None => 1,
        });
        counts.sum()
    }

    /// A line such as `3<tab>1<tab>src/main.rs`, in words.
    fn counted(line: &str) -> Option<String> {
        let mut parts = line.splitn(3, '\t');
        let (came, went, file) = (parts.next()?, parts.next()?, parts.next()?);
        Some(format!("{file}: +{came} -{went}"))
    }
}

/// A line of an answer.
trait WithinLine {
    /// It, or its beginning with how much is left out.
    fn within_line(&self) -> String;
}

impl WithinLine for str {
    fn within_line(&self) -> String {
        let signs = self.chars().count();
        if signs <= LINE {
            return self.to_owned();
        }
        let first: String = self.chars().take(LINE).collect();
        format!("{first} [… {} more signs]", signs - LINE)
    }
}
