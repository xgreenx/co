//! What belongs to the code that a plain command showed, beside its own answer: the rest of each function that a read cut, and
//! for a name that a search looked for where it stands, who uses it, and its code. `[plain_code]` in `build/triggers.toml`
//! switches it. `co hook post` has a process of its own look for it, `co hook beside`, which it ends where that takes too long.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    env,
    fs,
    io::{
        self,
        Read as _,
    },
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command,
    CommandRunner as _,
    HookRoom,
    Refusal,
    System,
    ToolUseId,
};
use co_review::kept::PlainRead;
use serde::Deserialize;

use crate::{
    Context,
    cmd::{
        code::{
            Beside,
            Indexed,
            Plain,
            Reader,
        },
        hook::{
            call::ToolCall,
            post::{
                Conversation,
                GAP,
                HookAdditions,
            },
            searched::Searches as _,
            seen::{
                Seen,
                SeenPart,
            },
            triggers::Table,
        },
    },
};

/// The fewest lines, one behind the other, that are taken for a read of a file.
const RUN: usize = 3;
/// The fewest signs of such lines without their numbers: a few braces stand in every file.
const SIGNS: usize = 24;
/// The most files that one answer is looked for in.
const FILES: usize = 24;
/// How long a look that takes too long has to end once told.
const GRACE: Duration = Duration::from_millis(100);
/// The programs whose files are not of this machine, and `co`, which knows what it printed.
const ELSEWHERE: [&str; 3] = ["ssh", "docker", "co"];

/// `co hook beside`.
#[derive(Debug, Args)]
pub struct BesideHook {
    /// The most characters that the text may take.
    #[arg(long)]
    room: usize,
}

/// Claude Code's hook input, the fields that tell what a plain command showed, and to whom.
#[derive(Debug, Deserialize)]
struct PlainInput {
    session_id: String,
    tool_use_id: ToolUseId,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    transcript_path: Option<PathBuf>,
    #[serde(flatten)]
    call: ToolCall,
}

/// The code that a tool call may have shown.
trait ShowsCode {
    /// Whether it may have: a cheap look, so that no other call waits for more.
    fn may_show_code(&self) -> bool;

    /// The files that its words name, with the commit that they are read at where one stands before each.
    fn names_files(&self) -> (Option<String>, BTreeSet<String>);

    /// What it showed.
    fn showed(&self) -> &str;
}

/// Whether the end of `path` is that of a file, which no option and no number has.
fn is_file(path: &str) -> bool {
    let end = Path::new(path).extension().and_then(|end| end.to_str());
    end.is_some_and(|end| end.chars().all(|sign| sign.is_ascii_alphabetic()))
        && !path.contains(['$', '*', '{'])
}

impl ShowsCode for ToolCall {
    fn may_show_code(&self) -> bool {
        let is_elsewhere = |word: &str| {
            let program = word.rsplit('/').next().unwrap_or(word);
            ELSEWHERE.contains(&program)
        };
        !self.went_to_a_file()
            && match &*self.tool_name {
                "Read" => true,
                "Bash" => {
                    !self.showed().is_empty()
                        && !self.tool_input.programs().any(is_elsewhere)
                        && (!self.searched().is_empty()
                            || !self.names_files().1.is_empty())
                }
                _ => false,
            }
    }

    fn names_files(&self) -> (Option<String>, BTreeSet<String>) {
        if let Some(path) = &self.tool_input.file_path {
            return (None, BTreeSet::from([path.clone()]));
        }
        let mut commits = BTreeSet::new();
        let mut files = BTreeSet::new();
        for word in self.tool_input.arguments() {
            let (commit, path) = match word.split_once(':') {
                Some((commit, path)) => (Some(commit), path),
                None => (None, word),
            };
            if is_file(path) && files.len() < FILES {
                commits.insert(commit);
                files.insert(path.to_owned());
            }
        }
        // Of several commits none tells which one a line is of.
        match commits.len() {
            0 | 1 => (commits.pop_first().flatten().map(str::to_owned), files),
            _ => (None, BTreeSet::new()),
        }
    }

    fn showed(&self) -> &str {
        let answer = self.tool_response.as_ref();
        let text = answer.and_then(|answer| {
            let file = answer.file.as_ref().map(|file| &file.content);
            answer.stdout.as_ref().or(file)
        });
        text.map_or("", String::as_str)
    }
}

/// A line of an answer that tells where it stands, as `grep -n` and `cat -n` write it.
struct Numbered<'l> {
    /// The file, where it names one.
    path: Option<&'l str>,
    number: usize,
    text: &'l str,
    /// Whether a search found it, or it stands around what one found.
    is_hit: bool,
}

impl<'l> Numbered<'l> {
    fn of(line: &'l str) -> Option<Numbered<'l>> {
        let read = |line: &'l str, path| {
            let line = line.trim_start();
            let digits = line.find(|sign: char| !sign.is_ascii_digit())?;
            let (number, rest) = line.split_at(digits);
            Some(Numbered {
                path,
                number: number.parse().ok()?,
                text: rest.strip_prefix([':', '-', '\t'])?,
                is_hit: !rest.starts_with('\t'),
            })
        };
        read(line, None).or_else(|| {
            // `src/a.rs:40:text`, and `src/a.rs-40-text` for the lines around a hit.
            let mut ends = line.match_indices([':', '-']);
            ends.find_map(|(at, _)| {
                let path = line.get(..at).filter(|path| is_file(path))?;
                read(line.get(at + 1..)?, Some(path))
            })
        })
    }
}

/// A file that an answer may show lines of.
struct Shown<'t> {
    file: &'t str,
    text: &'t str,
    lines: Vec<&'t str>,
    /// Where each line stands, counted from 0.
    at: HashMap<&'t str, Vec<usize>>,
    /// Those that the answer shows, counted from 1.
    has: BTreeSet<usize>,
    /// Those of them that it shows as a read, and no hit of a search.
    reads: BTreeSet<usize>,
}

impl<'t> Shown<'t> {
    fn of((file, text): (&'t String, &'t String)) -> Shown<'t> {
        let lines: Vec<&str> = text.lines().collect();
        let mut at: HashMap<&str, Vec<usize>> = HashMap::new();
        for (nth, line) in lines.iter().enumerate() {
            at.entry(line).or_default().push(nth);
        }
        Shown {
            file,
            text,
            lines,
            at,
            has: BTreeSet::new(),
            reads: BTreeSet::new(),
        }
    }

    /// Whether `path` names it, from whatever folder.
    fn is_at(&self, path: &str) -> bool {
        let path = path.trim_start_matches("./");
        Path::new(self.file).ends_with(path) || Path::new(path).ends_with(self.file)
    }

    /// Takes the numbered `line`, where it stands there so.
    fn takes(&mut self, line: &Numbered<'_>) -> bool {
        let there = line
            .number
            .checked_sub(1)
            .and_then(|nth| self.lines.get(nth));
        let is_there = line.path.is_none_or(|path| self.is_at(path))
            && there.is_some_and(|there| *there == line.text);
        if is_there {
            self.has.insert(line.number);
            if !line.is_hit {
                self.reads.insert(line.number);
            }
        }
        is_there
    }

    /// The longest run of its lines that `printed` begins with; none for one that is short, or stands at two places.
    fn run(&self, printed: &[&str]) -> Option<Range<usize>> {
        let places = self.at.get(printed.first()?)?;
        let run = |from: usize| {
            let there = self.lines.get(from..).unwrap_or_default();
            let same = there
                .iter()
                .zip(printed)
                .take_while(|(one, two)| one == two);
            from..from + same.count()
        };
        let runs: Vec<Range<usize>> = places.iter().map(|from| run(*from)).collect();
        let longest = runs.iter().map(Range::len).max()?;
        let mut best = runs.into_iter().filter(|run| run.len() == longest);
        let first = best.next()?;
        let signs = self.lines.get(first.clone())?.iter();
        let signs: usize = signs.map(|line| line.trim().len()).sum();
        (best.next().is_none() && longest >= RUN && signs >= SIGNS).then_some(first)
    }

    /// Its lines that follow one another, as a read shows them.
    fn runs(&self) -> Vec<(String, Range<u32>)> {
        let mut runs: Vec<Range<usize>> = Vec::new();
        for line in &self.reads {
            match runs.last_mut() {
                Some(last) if last.end == *line => last.end += 1,
                _ => runs.push(*line..line + 1),
            }
        }
        let runs = runs.into_iter().filter(|run| run.len() >= RUN);
        runs.filter_map(|run| {
            let run = run.start.try_into().ok()?..run.end.try_into().ok()?;
            Some((self.file.to_owned(), run))
        })
        .collect()
    }
}

/// What `answer` shows of the files whose `texts` are given, and where it reads on in one.
fn shown_in(
    answer: &str,
    texts: &BTreeMap<String, String>,
) -> (PlainRead, Vec<(String, Range<u32>)>) {
    let mut files: Vec<Shown<'_>> = texts.iter().map(Shown::of).collect();
    let printed: Vec<&str> = answer.lines().collect();
    let mut nth = 0;
    while let Some(line) = printed.get(nth) {
        if let Some(numbered) = Numbered::of(line)
            && files.iter_mut().any(|file| file.takes(&numbered))
        {
            nth += 1;
            continue;
        }
        let rest = printed.get(nth..).unwrap_or_default();
        let runs = files.iter_mut().filter_map(|file| {
            let run = file.run(rest)?;
            Some((file, run))
        });
        nth += match runs.max_by_key(|(_, run)| run.len()) {
            Some((file, run)) => {
                file.has.extend(run.start + 1..run.end + 1);
                file.reads.extend(run.start + 1..run.end + 1);
                run.len()
            }
            None => 1,
        };
    }
    let mut read = PlainRead::default();
    for file in files.iter().filter(|file| !file.has.is_empty()) {
        read.add((file.file, file.text), file.has.iter().copied());
    }
    (read, files.iter().flat_map(Shown::runs).collect())
}

impl BesideHook {
    /// Prints what belongs to the code that the call of the hook's input on standard input showed, as [`Beside`]; nothing where
    /// nothing is known of it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text).map_err(Refusal::of)?;
        let input: PlainInput = serde_json::from_str(&text).map_err(Refusal::of)?;
        if let Some(beside) = self.beside(ctx, &input)? {
            let beside = serde_json::to_string(&beside).map_err(Refusal::of)?;
            writeln!(ctx.out, "{beside}").map_err(Refusal::of)?;
        }
        Ok(ExitCode::SUCCESS)
    }

    fn beside(
        &self,
        ctx: &Context<'_>,
        input: &PlainInput,
    ) -> Result<Option<Beside>, Refusal> {
        let PlainInput {
            session_id,
            tool_use_id: ToolUseId(id),
            cwd,
            call,
            ..
        } = input;
        if !call.may_show_code() {
            return Ok(None);
        }
        let home = ctx.company.home()?;
        let conversation: Conversation = session_id.parse().map_err(Refusal::of)?;
        let Some(folder) = call.works_in(cwd.as_deref(), home) else {
            return Ok(None);
        };
        // A path may be that of a file.
        let folder = match folder.is_dir() {
            true => folder,
            false => folder.parent().map(Path::to_owned).unwrap_or_default(),
        };
        let names = call.searched();
        let (commit, mut files) = call.names_files();
        let answer = call.showed();
        if !names.is_empty() {
            let hits = answer.lines().filter_map(|line| Numbered::of(line)?.path);
            files.extend(hits.take(FILES).map(str::to_owned));
        }
        let indexed = Indexed::at(&folder, commit.as_deref(), &ctx.company, |_| None)?;
        let Some(indexed) = indexed else {
            return Ok(None);
        };
        let texts = indexed.texts(&files, &folder)?;
        let (read, runs) = shown_in(answer, &texts);
        // The command may run where the system refuses it folders that this process may open. Lines of a file there, in its own
        // answer, prove that it reads that clone.
        if read.is_empty() {
            return Ok(None);
        }
        let plain = Plain {
            call: id,
            read,
            runs,
            names: &names,
        };
        let reader = Reader::in_conversation(home, &conversation);
        indexed.beside(plain, self.room, &reader).map(Some)
    }
}

impl HookAdditions<'_> {
    /// Adds what belongs to the code that `call` showed, the hook's input being `text`, within the room left after `added`.
    /// Nothing where the settings do not switch it on, where it is not known, or where that takes longer than they allow.
    pub(crate) fn add_beside(
        &self,
        call: &ToolCall,
        text: &str,
        added: &mut Vec<String>,
    ) {
        if !call.may_show_code() {
            return;
        }
        let table = Table::of(self.company.build()).inspect_err(
            |error| tracing::warn!(%error, "co hook: the trigger rules did not read"),
        );
        let Some(within) = table.ok().and_then(|table| table.plain_code()) else {
            return;
        };
        let mut room = HookRoom::hook();
        room.take(&added.join(GAP));
        room.take(GAP);
        match self.beside(text, room, within) {
            Ok(beside) => added.extend(beside),
            Err(error) => {
                tracing::debug!(%error, "co hook: what belongs to that code is not told");
            }
        }
    }

    /// What `co hook beside` says of the input `text`, noted as read; none where it says nothing.
    fn beside(
        &self,
        text: &str,
        mut room: HookRoom,
        within: Duration,
    ) -> Result<Option<String>, Refusal> {
        let program = env::current_exe().map_err(Refusal::of)?;
        let program = program.display().to_string();
        let most = room.left().to_string();
        let asked = [&program, "hook", "beside", "--room", &most].map(str::to_owned);
        let done = System { grace: GRACE }.run(&Command::new(asked, within).input(text));
        let done = done.and_then(|done| done.checked()).map_err(Refusal::of)?;
        if done.stdout.is_empty() {
            return Ok(None);
        }
        let Beside { marks, text: told } =
            serde_json::from_slice(&done.stdout).map_err(Refusal::of)?;
        let told = told.trim_end();
        // What is not shown is not noted as read.
        if !room.take(told) {
            return Ok(None);
        }
        let input: PlainInput = serde_json::from_str(text).map_err(Refusal::of)?;
        let transcript = input.transcript_path.map(fs::metadata);
        if let Some(Ok(transcript)) = transcript {
            let length = transcript.len();
            let seen = Seen::of(self.home, self.conversation);
            for mark in marks {
                seen.add(&SeenPart { mark, length }).map_err(Refusal::of)?;
            }
        }
        Ok((!told.is_empty()).then(|| told.to_owned()))
    }
}
