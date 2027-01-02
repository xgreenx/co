//! `co code --history <what>`: the commits that changed a function, a file, a folder or a text.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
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
    Random as _,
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
        self,
        Choice,
        Source,
        Tree,
        Within,
    },
};

/// The lines of a message that say who sent it, and nothing of the change.
const SENT_BY: [&str; 3] = ["Signed-off-by:", "Co-authored-by:", "Assisted-by:"];

/// What has a history.
enum Subject {
    /// Lines of a file, and those that they were before.
    Lines(String, Range<u32>),
    /// A file by its path, under its earlier names too.
    File(String),
    /// What an earlier commit had at a path where nothing is now.
    Gone(String),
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
            Subject::Gone(path) => {
                format!("changed what was at {}", path.escape_debug())
            }
            Subject::Folder(path) => {
                let path = path.escape_debug();
                format!("changed the folder {path}, merges passed over")
            }
            Subject::Text => format!("add or remove this text{place}"),
        }
    }
}

/// One question about history, as somebody asked it.
#[derive(Clone, Copy)]
struct Question<'q> {
    what: &'q str,
    /// The commit up to which it is asked.
    at: &'q Sha,
    within: Option<&'q Within>,
    /// Whether it is looked for as a text, whatever else it is.
    is_text: bool,
    /// How many of the newest commits are passed over.
    skip: usize,
}

/// How git writes a commit of a history: its parts stand between words that nobody who wrote a commit can know.
struct Form {
    begins: String,
    ends: String,
}

impl Form {
    fn new() -> Result<Form, Refusal> {
        let [begins, ends] = [<[u8; 16]>::random(), <[u8; 16]>::random()]
            .map(|word| word.map(|word| format!("{:032x}", u128::from_be_bytes(word))));
        Ok(Form {
            begins: begins.map_err(Refusal::of)?,
            ends: ends.map_err(Refusal::of)?,
        })
    }

    /// The switch that has git write so.
    fn switch(&self) -> String {
        format!("--format={}%H%x00%cs%x00%P%x00%B{}", self.begins, self.ends)
    }

    /// The commits that `told` holds, with what each changed: of a text that is looked for the lines that `holds` it. None where
    /// one of them does not read.
    fn commits(&self, told: &str, holds: Option<&str>) -> Option<Vec<Commit>> {
        let commits = told.split(&*self.begins).skip(1);
        commits
            .map(|one| Commit::read(one, &self.ends, holds))
            .collect()
    }
}

/// A question to git about commits.
struct Log<'l> {
    source: &'l Source<'l>,
    form: &'l Form,
    /// The commit up to which it is asked.
    at: &'l Sha,
    /// Its words, with [`Log::SWITCHES`] behind the third.
    asked: &'l [&'l str],
    /// The text that is looked for, where it is one.
    holds: Option<&'l str>,
}

impl Log<'_> {
    /// Where the switches of `log` begin among the words, before a commit and paths.
    const SWITCHES: usize = 3;
    /// Those by which it tells the lines that a commit changed.
    const PATCH: [&str; 2] = ["-p", "-U0"];

    /// What git answers to `asked`.
    fn reads(&self, asked: &[&str]) -> Result<Vec<Commit>, Refusal> {
        let done = self.source.asks(asked).and_then(Done::checked);
        let told = done.map_err(Refusal::of)?.stdout;
        let commits = self
            .form
            .commits(&String::from_utf8_lossy(&told), self.holds);
        commits.ok_or_else(|| {
            Refusal::new(
                "co code: what git tells of these commits does not read".to_owned(),
            )
        })
    }

    /// All commits, asked for with these `switches` too.
    fn all(&self, switches: &[&str]) -> Result<Vec<Commit>, Refusal> {
        let (log, rest) = self.asked.split_at(Self::SWITCHES);
        self.reads(&[log, switches, rest].concat())
    }

    /// All commits, and of the merges those that differ from what git makes of their sides: they brought something by themselves,
    /// or threw away what a side brought.
    fn with_merges(&self) -> Result<Vec<Commit>, Refusal> {
        if self.holds.is_none() {
            return self.merged(self.followed()?);
        }
        // By the same walk git would tell all that each merge took from each of its sides.
        let mut commits = self.all(&["-m"])?;
        let mut told = BTreeSet::new();
        // Git tells a merge once for each side.
        commits.retain(|one| told.insert(one.id.clone()));
        self.merged(Log::ordered(commits, self.all(&Log::PATCH)?))
    }

    /// The merges of `all`, and between them, as they stand there, the commits of `own`, which tell what they changed.
    fn ordered(all: Vec<Commit>, own: Vec<Commit>) -> Vec<Commit> {
        let order: Vec<Sha> = own.iter().map(|one| one.id.clone()).collect();
        let mut own: BTreeMap<Sha, Commit> =
            own.into_iter().map(|one| (one.id.clone(), one)).collect();
        let mut ordered = Vec::new();
        for one in all {
            if one.is_merge() {
                ordered.push(one);
            } else if let Some(one) = own.remove(&one.id) {
                ordered.push(one);
            }
        }
        ordered.extend(order.iter().filter_map(|id| own.remove(id)));
        ordered
    }

    /// The commits that changed a file under its names, and each merge between them that differs there from one of its sides. At a
    /// merge that is compared with a side git would follow another file, one that is like this and older.
    fn followed(&self) -> Result<Vec<Commit>, Refusal> {
        let own = self.all(&[])?;
        let form = self.form.switch();
        let mut asked = Log::begins(&form);
        asked.extend(["--full-history", self.at.as_str(), "--"]);
        asked.extend(self.paths());
        let files = Log::files(&own);
        asked.extend(files.iter().map(String::as_str));
        let all = self.reads(&asked)?;
        Ok(Log::ordered(all, own))
    }

    /// The paths that it asks for.
    fn paths(&self) -> &[&str] {
        let at = self.asked.iter().position(|word| *word == "--");
        at.map_or(&[], |at| &self.asked[at + 1..])
    }

    /// The files that `commits` changed, as git reads them: one had other names in older commits.
    fn files(commits: &[Commit]) -> BTreeSet<String> {
        let changes = commits.iter().flat_map(|one| &one.changes);
        let changes = changes.filter(|change| !change.file.is_empty());
        changes.map(|change| tree::literal(&change.file)).collect()
    }

    /// `commits` with what each merge changed by itself, without the merges that changed nothing so.
    fn merged(&self, commits: Vec<Commit>) -> Result<Vec<Commit>, Refusal> {
        let files = Log::files(&commits);
        // Git makes no merge of more than two sides again: of these it tells what no side has.
        let mut own = self.own(
            "--diff-merges=remerge",
            &files,
            (&commits, |sides| sides == 2),
        )?;
        own.extend(self.own("--cc", &files, (&commits, |sides| sides > 2))?);
        let told = commits.into_iter().filter_map(|mut one| {
            if one.is_merge() {
                one.changes = own.remove(&one.id).unwrap_or_default();
            }
            (!one.is_merge() || !one.changes.is_empty()).then_some(one)
        });
        Ok(told.collect())
    }

    /// What each merge of `commits` changed by itself in `files`, as git tells it by `switch`, of those with as many `sides`.
    fn own(
        &self,
        switch: &str,
        files: &BTreeSet<String>,
        (commits, has): (&[Commit], impl Fn(usize) -> bool),
    ) -> Result<BTreeMap<Sha, Vec<Change>>, Refusal> {
        let merges = commits.iter().filter(|one| has(one.sides));
        let merges: Vec<&str> = merges.map(|one| one.id.as_str()).collect();
        if merges.is_empty() {
            return Ok(BTreeMap::new());
        }
        let form = self.form.switch();
        let mut asked = Log::begins(&form);
        asked.extend(["--no-walk=unsorted", switch, "-p", "-U0"]);
        asked.extend(merges);
        asked.push("--");
        asked.extend(self.paths());
        if self.holds.is_none() {
            asked.extend(files.iter().map(String::as_str));
        }
        let own = self.reads(&asked)?.into_iter();
        Ok(own.map(|one| (one.id, one.changes)).collect())
    }

    /// The words with which each question about commits in this `form` begins.
    fn begins(form: &str) -> Vec<&str> {
        vec![
            "-c",
            "core.quotePath=false",
            "log",
            "--no-color",
            "--no-ext-diff",
            form,
        ]
    }
}

/// A commit of a history.
struct Commit {
    id: Sha,
    /// How many commits it goes on from: a merge has several.
    sides: usize,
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
    /// The same with the first line of each commit alone.
    pub(crate) essential: String,
    /// Whether one of them has a commit.
    pub(crate) is_found: bool,
}

impl Histories {
    /// What says the same in both forms.
    fn of(text: String) -> Histories {
        Histories {
            essential: text.clone(),
            text,
            is_found: false,
        }
    }

    /// Adds what stands behind these.
    fn add(&mut self, other: Histories) {
        self.text += &other.text;
        self.essential += &other.essential;
        self.is_found |= other.is_found;
    }
}

impl Indexed {
    /// The history of all that `asked` names for it, up to the commit that is read. A question that git does not answer says so,
    /// and the others have their answers.
    pub(crate) fn histories(&self, asked: &CodeArgs) -> Result<Histories, Refusal> {
        let Tree::Commit(at) = &self.tree else {
            return Err(Refusal::new(
                "co code: a history is of commits, and not of a folder".to_owned(),
            ));
        };
        let runner = SteadyGit::default();
        let mut source = self.source(&runner)?.of_history();
        let within = source.within(&asked.places, &here()?)?;
        let mut told = Histories::default();
        for what in &asked.history {
            let question = Question {
                what,
                at,
                within: within.as_ref(),
                is_text: asked.text,
                skip: asked.skip,
            };
            let mut answer = self.history(&mut source, &question);
            // Past the newest ones it may have no others, and it was found.
            if asked.skip == 0
                && let Some(bare) = Choice::between_marks(what)
                && answer.as_ref().is_ok_and(|one| !one.is_found)
            {
                told.add(Histories::of(format!(
                    "\nNo commit changed `{what}`: it is looked for without the marks around it.\n"
                )));
                let question = Question {
                    what: &bare,
                    ..question
                };
                answer = self.history(&mut source, &question);
            }
            told.add(answer.unwrap_or_else(|error| {
                Histories::of(format!(
                    "\n## History of `{what}`\nIt is not told: {error}\n"
                ))
            }));
        }
        Ok(told)
    }

    fn history(
        &self,
        source: &mut Source<'_>,
        question: &Question<'_>,
    ) -> Result<Histories, Refusal> {
        let what = question.what;
        let subjects = match question.is_text {
            true => vec![Subject::Text],
            false => self.subjects(source, question)?,
        };
        let mut told = Histories::default();
        let is_name = !question.is_text
            && matches!(
                self.meant(what, question.within),
                Meant::One(..) | Meant::Several(_)
            );
        if is_name && source.has_folder(what) {
            let below = self.command(&["--history", &format!("{what}/")]);
            told.add(Histories::of(format!(
                "\n`{what}` is a folder too: `{below}` tells its history.\n"
            )));
        }
        for subject in &subjects {
            let one = self.commits(source, (question, subject));
            told.add(one.unwrap_or_else(|error| {
                let changed = subject.told("");
                Histories::of(format!(
                    "\n## History of `{what}`\nWhich commits {changed} is not told: {error}\n"
                ))
            }));
        }
        Ok(told)
    }

    /// What the word means: files, items, a folder, else a text.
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
            Meant::Several(all) => return Ok(all.iter().map(item).collect()),
            // A bare name is a word like others, and a type may be before it in many places.
            Meant::Parts(all) if word.contains("::") => {
                let lines = all.into_iter().map(|(of, part)| {
                    Subject::Lines(of.at.file, part.line..part.line + 1)
                });
                return Ok(lines.collect());
            }
            Meant::File(file, _) => return Ok(vec![Subject::File(file)]),
            Meant::Files(files) => {
                return Ok(files.into_iter().map(Subject::File).collect());
            }
            Meant::Parts(_) | Meant::Nothing => {}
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
        // A path that is gone has its history still, one without an ending too.
        let is_path = !word.contains(char::is_whitespace);
        if is_path && let Some(path) = self.gone(source, (question, &from))? {
            return Ok(vec![Subject::Gone(path)]);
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

    /// The commits that changed `subject`, the newest first.
    fn commits(
        &self,
        source: &Source<'_>,
        (question, subject): (&Question<'_>, &Subject),
    ) -> Result<Histories, Refusal> {
        let Question {
            what,
            at,
            within,
            skip,
            ..
        } = question;
        let told_of = within.map(Within::told).unwrap_or_default();
        let mut text = format!(
            "\n## History of `{what}`\nThe commits up to {} that {}:\n",
            at.short_sha(),
            subject.told(&told_of)
        );
        let form = Form::new()?;
        let switch = form.switch();
        let lines;
        let place;
        let searched;
        let mut asked = Log::begins(&switch);
        match subject {
            Subject::Lines(file, of) => {
                lines = format!(
                    "-L{},{}:{file}",
                    of.start,
                    of.end.saturating_sub(1).max(of.start)
                );
                asked.extend(["--cc", "-U0", &lines, at.as_str()]);
            }
            Subject::File(path) | Subject::Gone(path) => {
                place = tree::literal(path);
                asked.extend(["-p", "-U0", "--follow", at.as_str(), "--", &place]);
            }
            Subject::Folder(path) => {
                place = tree::literal(path);
                asked.extend([
                    "--numstat",
                    "--no-merges",
                    "--full-history",
                    at.as_str(),
                    "--",
                    &place,
                ]);
            }
            Subject::Text => {
                searched = format!("-S{what}");
                // By itself git passes over a side whose change a merge threw away.
                asked.extend(["--full-history", &searched, at.as_str(), "--"]);
                let places = within.iter().flat_map(|within| &within.paths);
                asked.extend(places.map(String::as_str));
            }
        }
        let log = Log {
            source,
            form: &form,
            at,
            asked: &asked,
            holds: matches!(subject, Subject::Text).then_some(*what),
        };
        let mut lacks = "";
        let commits = match subject {
            // Of lines git names a merge alone, and not what it changed there.
            Subject::Lines(..) | Subject::Folder(_) => log.all(&[])?,
            Subject::File(_) | Subject::Gone(_) | Subject::Text => {
                log.with_merges().or_else(|error| {
                    tracing::warn!(%error, "co code: what merges changed is not told");
                    lacks = " What a merge changed by itself was not found in time.";
                    match log.holds {
                        Some(_) => log.all(&Log::PATCH),
                        None => log.all(&[]),
                    }
                })?
            }
        };
        // Git's own `--skip` counts commits that a history does not tell.
        let commits: Vec<Commit> = commits.into_iter().skip(*skip).collect();
        if commits.is_empty() {
            let is_pattern =
                matches!(subject, Subject::Text) && Choice::loose(what).is_pattern();
            let reads = match is_pattern {
                true => " A history looks for a text sign for sign, and as no pattern.",
                false => "",
            };
            let none = if *skip == 0 { "None." } else { "No others." };
            writeln!(text, "{none}{reads}{lacks}{}", self.begins_late(source)?).ok();
            return Ok(Histories::of(text));
        }
        let git = self.git();
        let mut told = Histories::of(text);
        told.is_found = true;
        for commit in &commits {
            told.text += &commit.told(&git);
            told.essential += &commit.first();
        }
        writeln!(told.essential, "`{git} show <commit>` prints one.").ok();
        let ends = format!("These are all.{lacks}{}\n", self.begins_late(source)?);
        told.text += &ends;
        told.essential += &ends;
        Ok(told)
    }

    /// What is said where the clone holds the newer part of the history alone.
    fn begins_late(&self, source: &Source<'_>) -> Result<String, Refusal> {
        let asked = source.asks(&["rev-parse", "--is-shallow-repository"]);
        let done = asked.and_then(Done::checked).map_err(Refusal::of)?;
        Ok(match done.stdout.trim_ascii() {
            b"true" => format!(
                " This clone holds the newer part of the history alone, so older ones may be missing: `{} fetch --unshallow` \
                 brings them.",
                self.git()
            ),
            _ => String::new(),
        })
    }

    /// How git is asked about its commits where the command is typed.
    fn git(&self) -> String {
        match self.is_named || self.is_elsewhere {
            true => format!("git -C {}", super::quoted(&self.clone.to_string_lossy())),
            false => "git".to_owned(),
        }
    }
}

impl Commit {
    fn is_merge(&self) -> bool {
        self.sides > 1
    }

    /// The one that `told` holds, as [`Form`] has git write it up to the word that `ends` its message, with what it changed: of a
    /// text that is looked for the lines that `holds` it.
    fn read(told: &str, ends: &str, holds: Option<&str>) -> Option<Commit> {
        let (id, rest) = told.split_once('\0')?;
        let (date, rest) = rest.split_once('\0')?;
        let (parents, rest) = rest.split_once('\0')?;
        let (message, changed) = rest.split_once(ends)?;
        let mut changes = Change::all(changed);
        if let Some(text) = holds {
            for change in &mut changes {
                change.lines.retain(|line| line.contains(text));
            }
            changes.retain(|change| !change.lines.is_empty());
        }
        Some(Commit {
            id: id.parse().ok()?,
            sides: parents.split_whitespace().count(),
            date: date.to_owned(),
            message: message.trim().to_owned(),
            changes,
        })
    }

    /// Its first line in an answer.
    fn first(&self) -> String {
        let first = self.message.lines().find(Commit::is_said);
        let id = self.id.short_sha();
        format!("- {id} {}: {}\n", self.date, first.unwrap_or_default())
    }

    /// Whether a line of a message says something of the change.
    fn is_said(line: &&str) -> bool {
        !SENT_BY.iter().any(|sent| line.starts_with(sent))
    }

    /// Its lines in an answer, with those that it changed; `git` shows a merge.
    fn told(&self, git: &str) -> String {
        let id = self.id.short_sha();
        let mut told = self.first();
        let message = self.message.lines().filter(Commit::is_said).skip(1);
        for line in message.filter(|line| !line.trim().is_empty()) {
            writeln!(told, "    {line}").ok();
        }
        if self.is_merge() && self.changes.is_empty() {
            writeln!(
                told,
                "    [a merge, which differs there from each of its sides: `{git} show {id}`]"
            )
            .ok();
        }
        for Change { file, lines } in &self.changes {
            if !file.is_empty() {
                writeln!(told, "  {}:", file.escape_debug()).ok();
            }
            for line in lines {
                writeln!(told, "    {line}").ok();
            }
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
        let mut hunk = Hunk::default();
        for line in told.lines() {
            if hunk.goes_on() {
                if let Some(line) = hunk.takes(line)
                    && let Some(change) = all.last_mut()
                {
                    change.lines.push(line);
                }
            } else if let Some(("rename" | "copy", _)) = line.split_once(" from ") {
                // From here on the history is that of the other file.
                all.push(Change {
                    file: String::new(),
                    lines: vec![line.to_owned()],
                });
            } else if let Some(path) = line.strip_prefix("--- ") {
                before = Change::path(path, "a/");
            } else if let Some(path) = line.strip_prefix("+++ ") {
                let file = match path {
                    "/dev/null" => before.clone(),
                    path => Change::path(path, "b/"),
                };
                all.push(Change {
                    file,
                    lines: Vec::new(),
                });
            } else if line.starts_with("@@") {
                hunk = Hunk::of(line);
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

    /// The path that `written` holds behind `side`: git puts a tab behind one with a space, and quotes one with odd signs.
    fn path(written: &str, side: &str) -> String {
        let path = written.trim_end_matches('\t');
        let bare = path
            .strip_prefix('"')
            .and_then(|path| path.strip_suffix('"'));
        let path = bare.unwrap_or(path);
        path.strip_prefix(side).unwrap_or(path).to_owned()
    }

    /// A line such as `3<tab>1<tab>src/main.rs`, in words.
    fn counted(line: &str) -> Option<String> {
        let mut parts = line.splitn(3, '\t');
        let (came, went, file) = (parts.next()?, parts.next()?, parts.next()?);
        Some(format!("{file}: +{came} -{went}"))
    }
}

/// The part of a hunk that is still to come. That of a merge tells its lines beside each of its sides.
#[derive(Default)]
struct Hunk {
    /// How many lines of each side.
    sides: Vec<usize>,
    /// How many of what came of them.
    own: usize,
}

impl Hunk {
    /// The one that `head` begins, as `@@ -3,2 +4 @@`, and of a merge as `@@@ -3,2 -3 +4 @@@`.
    fn of(head: &str) -> Hunk {
        let mut hunk = Hunk::default();
        for part in head.split(' ').skip(1) {
            let count = part
                .split_once(',')
                .map_or(Some(1), |(_, count)| count.parse().ok());
            let count = count.unwrap_or_default();
            match part.chars().next() {
                Some('-') => hunk.sides.push(count),
                Some('+') => hunk.own = count,
                _ => break,
            }
        }
        hunk
    }

    fn goes_on(&self) -> bool {
        self.own > 0 || self.sides.iter().any(|left| *left > 0)
    }

    /// Takes the next `line`, and gives it behind one `-` or `+`; none for one that every side has too.
    fn takes(&mut self, line: &str) -> Option<String> {
        let (signs, text) = line.split_at_checked(self.sides.len())?;
        // As git says of a file whose last line has no end.
        if !signs.bytes().all(|sign| b"+- ".contains(&sign)) {
            return None;
        }
        let is_gone = signs.contains('-');
        let of_side = if is_gone { '-' } else { ' ' };
        for (left, sign) in self.sides.iter_mut().zip(signs.chars()) {
            *left = left.saturating_sub(usize::from(sign == of_side));
        }
        if is_gone {
            return Some(format!("-{text}"));
        }
        self.own = self.own.saturating_sub(1);
        signs.contains('+').then(|| format!("+{text}"))
    }
}

/// A line of an answer.
pub(crate) trait WithinLine {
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
