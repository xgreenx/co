//! The whole functions of which a plain command showed a part, beside its own answer: each that a read cut or a search hit, and
//! the code of a name that a search looked for. `[plain_code]` in `build/triggers.toml` switches it. `co hook post` has a process of its own look for it, `co hook beside`, which it ends where that takes too long.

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
use co_command::lock::LockFolder;
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    HookRoom,
    Refusal,
    RunError,
    Sha,
    SteadyGit,
    System,
    ToolUseId,
};
use co_review::kept::PlainRead;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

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
            lines::Lines,
            long::{
                Answered,
                Roomy,
            },
            post::{
                Conversation,
                GAP,
                HookAdditions,
                Kept,
            },
            searched::Searches as _,
            seen::{
                Seen,
                SeenPart,
            },
            shelltoml::ShellToml,
            triggers::{
                PlainCode,
                Table,
            },
        },
    },
};

/// The fewest signs of lines without their numbers that tell where they stand: a few braces stand in every file.
const SIGNS: usize = 12;
/// The file in the home's cache with a line for each look that took too long.
const LATE: &str = "co/plain/late.jsonl";
/// The file beside it with a line for each look that failed, and why.
const FAILED: &str = "co/plain/failed.jsonl";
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
    /// Tell the places that use a searched name too.
    #[arg(long)]
    callers: bool,
}

/// Claude Code's hook input, the fields that tell what a plain command showed, and to whom.
#[derive(Debug, Serialize, Deserialize)]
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

/// What the words of a call name.
#[derive(Default)]
struct Named {
    commits: BTreeSet<String>,
    files: BTreeSet<String>,
}

/// The code that a tool call may have shown.
trait ShowsCode {
    /// Whether it may have: a cheap look, so that no other call waits for more.
    fn may_show_code(&self) -> bool;

    /// The files that its words name, and the commits that it reads.
    fn names_files(&self) -> Named;

    /// The lines of its answer that name a file, as those of a search do.
    fn hits(&self) -> impl Iterator<Item = Line<'_>>;

    /// The commits that its answer names before a file, as `git grep` does.
    fn hit_commits(&self) -> BTreeSet<String>;

    /// What it showed.
    fn showed(&self) -> &str;
}

/// Whether the end of `path` is that of a file, which no option and no number has.
fn is_file(path: &str) -> bool {
    let end = Path::new(path).extension().and_then(|end| end.to_str());
    end.is_some_and(|end| end.chars().all(|sign| sign.is_ascii_alphabetic()))
        && !path.contains(['$', '*', '{'])
        && !path.starts_with("//")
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
                "Bash" | "Grep" => {
                    !self.showed().is_empty()
                        && !self.tool_input.programs().any(is_elsewhere)
                        && !(self.with_values().names_files().files.is_empty()
                            && self.hits().next().is_none())
                }
                _ => false,
            }
    }

    fn names_files(&self) -> Named {
        let given = &self.tool_input;
        // Grep's lines name no file where it looks in one alone.
        let alone = given.path.as_ref().filter(|path| is_file(path));
        if let Some(path) = given.file_path.as_ref().or(alone) {
            return Named {
                files: BTreeSet::from([path.clone()]),
                ..Named::default()
            };
        }
        let valued = given.valued();
        let mut commits: BTreeSet<&str> = valued.searched_at().collect();
        let mut files = BTreeSet::new();
        // A sign in a quoted pattern may part a file from its command, so each word counts.
        for word in given.typed() {
            let (commit, path) = match word.split_once(':') {
                Some((commit, path)) => (Some(commit), path),
                None => (None, word),
            };
            // `git show "${H}:$1"` in a function or a loop has its files elsewhere in the line.
            let is_elsewhere = commit.is_some() && path.starts_with('$');
            if is_file(path) || is_elsewhere {
                commits.extend(commit);
            }
            // A commit that the line does not tell leaves its file unread.
            if is_file(path) && !commit.is_some_and(|commit| commit.contains('$')) {
                files.insert(path.to_owned());
            }
        }
        commits.retain(|commit| !commit.contains('$'));
        let commits = commits.into_iter().map(str::to_owned).collect();
        Named { commits, files }
    }

    fn hits(&self) -> impl Iterator<Item = Line<'_>> {
        let lines = self.showed().lines().map(Line::of);
        lines.filter(|line| line.path.is_some())
    }

    fn hit_commits(&self) -> BTreeSet<String> {
        let mut commits: BTreeSet<&str> =
            self.hits().filter_map(|line| line.commit).collect();
        // What stands before a file is one by its form, or where `git grep` was given it.
        let valued = self.tool_input.valued();
        let is_given = |commit: &str| {
            let mut greps = valued.git_greps();
            greps.any(|mut git| git.words.any(|word| word == commit))
        };
        commits.retain(|commit| commit.parse::<Sha>().is_ok() || is_given(commit));
        commits.into_iter().map(str::to_owned).collect()
    }

    fn showed(&self) -> &str {
        let answer = self.tool_response.as_ref();
        let text = answer.and_then(|answer| match &*self.tool_name {
            "Read" => answer.file.as_ref().map(|file| &file.content),
            "Grep" => answer.content.as_ref(),
            _ => answer.stdout.as_ref(),
        });
        text.map_or("", String::as_str)
    }
}

/// A line of an answer, as `grep`, `grep -n`, `cat -n` or `sed` writes it.
struct Line<'l> {
    /// The commit before the file, as `git grep` writes it.
    commit: Option<&'l str>,
    /// The file, where it names one.
    path: Option<&'l str>,
    /// Its number there, where it tells that.
    number: Option<usize>,
    text: &'l str,
}

impl<'l> Line<'l> {
    fn of(line: &'l str) -> Line<'l> {
        if let Some((number, text)) = Line::numbered(line) {
            let number = Some(number);
            return Line {
                commit: None,
                path: None,
                number,
                text,
            };
        }
        // `src/a.rs:40:text` and `src/a.rs:text`, and with `-` in the place of `:` for the lines around a hit.
        let mut ends = line.match_indices([':', '-']);
        let named = ends.find_map(|(at, _)| {
            let path = line.get(..at).filter(|path| is_file(path))?;
            Some((path, line.get(at + 1..)?))
        });
        let (path, rest) = match named {
            Some((path, rest)) => (Some(path), rest),
            None => (None, line),
        };
        let (commit, path) = match path.and_then(|path| path.split_once(':')) {
            Some((commit, path)) => (Some(commit), Some(path)),
            None => (None, path),
        };
        match Line::numbered(rest).filter(|_| path.is_some()) {
            Some((number, text)) => Line {
                commit,
                path,
                number: Some(number),
                text,
            },
            None => Line {
                commit,
                path,
                number: None,
                text: rest,
            },
        }
    }

    /// The number that `line` begins with, and what stands behind it.
    fn numbered(line: &'l str) -> Option<(usize, &'l str)> {
        let line = line.trim_start();
        let digits = line.find(|sign: char| !sign.is_ascii_digit())?;
        let (number, rest) = line.split_at(digits);
        Some((number.parse().ok()?, rest.strip_prefix([':', '-', '\t'])?))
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
        }
    }

    /// Whether `path` names it, from whatever folder.
    fn is_at(&self, path: &str) -> bool {
        let path = path.trim_start_matches("./");
        Path::new(self.file).ends_with(path) || Path::new(path).ends_with(self.file)
    }

    /// Takes `line`, where it tells its number or its file and stands there so.
    fn takes(&mut self, line: &Line<'_>) -> bool {
        // A blank line stands anywhere.
        let is_blank = line.text.trim().is_empty();
        if is_blank || line.path.is_some_and(|path| !self.is_at(path)) {
            return false;
        }
        let number = match (line.number, line.path) {
            (Some(number), _) => {
                let there = number.checked_sub(1).and_then(|nth| self.lines.get(nth));
                (there == Some(&line.text)).then_some(number)
            }
            // It stands at one place alone, or nothing tells at which.
            (None, Some(_)) => match self.at.get(line.text).map(Vec::as_slice) {
                Some([nth]) => Some(nth + 1),
                _ => None,
            },
            (None, None) => None,
        };
        self.has.extend(number);
        number.is_some()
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
        (best.next().is_none() && signs >= SIGNS).then_some(first)
    }
}

/// What `answer` shows of the files whose `texts` are given.
fn shown_in(answer: &str, texts: &BTreeMap<String, String>) -> PlainRead {
    let mut files: Vec<Shown<'_>> = texts.iter().map(Shown::of).collect();
    let printed: Vec<&str> = answer.lines().collect();
    let mut nth = 0;
    while let Some(line) = printed.get(nth) {
        let line = Line::of(line);
        if files.iter_mut().any(|file| file.takes(&line)) {
            nth += 1;
            continue;
        }
        let rest = printed.get(nth..).unwrap_or_default();
        let runs = files.iter_mut().filter_map(|file| {
            let run = file.run(rest)?;
            Some((file, run))
        });
        let mut runs: Vec<_> = runs.collect();
        runs.sort_by_key(|(_, run)| run.len());
        let longest = runs.pop();
        // Of two files with the same lines nothing tells which one it is.
        let is_twice = runs.last().map(|(_, run)| run.len())
            == longest.as_ref().map(|(_, run)| run.len());
        nth += match longest {
            Some((file, run)) => {
                if !is_twice {
                    file.has.extend(run.start + 1..run.end + 1);
                }
                run.len()
            }
            None => 1,
        };
    }
    let mut read = PlainRead::default();
    for file in files.iter().filter(|file| !file.has.is_empty()) {
        read.add((file.file, file.text), file.has.iter().copied());
    }
    read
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
        let call = &call.with_values();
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
        let Named {
            mut commits,
            mut files,
        } = call.names_files();
        commits.extend(call.hit_commits());
        let answer = call.showed();
        // Of several commits none tells which one a line is of.
        let is_one = commits.len() < 2;
        let commit = commits.pop_first().filter(|_| is_one);
        files.retain(|_| is_one);
        let hits = call.hits().filter(|line| is_one || line.commit.is_none());
        files.extend(hits.filter_map(|line| line.path).map(str::to_owned));
        // Grep names files from where the conversation stands, whatever folder it looks in.
        if call.tool_name == "Grep"
            && let Some(cwd) = cwd.as_deref().map(Path::new)
        {
            let whole = |file: &String| cwd.join(file).to_string_lossy().into_owned();
            files = files.iter().map(whole).collect();
        }
        let indexed = Indexed::at(&folder, commit.as_deref(), &ctx.company, |_| None)?;
        let Some(indexed) = indexed else {
            return Ok(None);
        };
        let runner = SteadyGit::default();
        let mut source = indexed.source(&runner)?;
        let texts = indexed.texts(&mut source, (&files, &folder))?;
        let read = shown_in(answer, &texts);
        // Nothing is looked for in a clone of which the answer shows no line.
        if read.is_empty() {
            return Ok(Some(Beside {
                knows: indexed.knows(&names),
                ..Beside::default()
            }));
        }
        let plain = Plain {
            call: id,
            read,
            names: &names,
            callers: self.callers,
        };
        let reader = Reader::in_conversation(home, &conversation);
        let told = indexed.beside(plain, &mut source, (self.room, &reader))?;
        Ok(Some(told))
    }
}

/// What a look tells.
enum Told {
    /// The whole functions.
    Code(String),
    /// A name that was searched for, which `co code` knows.
    Name(String),
    /// It took longer than it may.
    Late,
    Nothing,
}

impl Told {
    /// What the conversation reads of a late look, so that it takes no silence for functions that stand whole.
    const LATE: &str = "The whole functions of which that shows a part were not found in time: `co code <file>:<line>`, \
                        typed in the clone, prints one.";
}

/// A look that took longer than it may, as a line of [`LATE`].
#[derive(Debug, Serialize)]
struct Late {
    at: Timestamp,
    /// How long it could take, in milliseconds.
    within: u128,
}

/// A look that failed, as a line of [`FAILED`].
#[derive(Debug, Serialize)]
struct Failed {
    at: Timestamp,
    why: String,
}

impl HookAdditions<'_> {
    /// The look for the whole functions of which `call` showed a part; none where the settings do not switch it on, or where the
    /// call shows no code.
    pub(crate) fn look(&self, call: &ToolCall) -> Option<PlainCode> {
        if !call.may_show_code() {
            return None;
        }
        let table = Table::of(self.company.build()).inspect_err(
            |error| tracing::warn!(%error, "co hook: the trigger rules did not read"),
        );
        table.ok()?.plain_code()
    }

    /// Adds what `look` finds for the call of the hook's input `text`, of which the conversation reads what `seen` holds: the
    /// whole functions, behind the output where `roomy` has more room than the hook's own text has after `added`; the answer is
    /// that output then. Else the line that names `co code`, where the call searched for a name of the index. One that
    /// takes longer than it may is written down, and a line says so.
    pub(crate) fn add_beside(
        &self,
        look: &PlainCode,
        (text, seen): (&str, &ToolCall),
        roomy: Option<Roomy>,
        added: &mut Vec<String>,
    ) -> Option<Answered> {
        let mut room = HookRoom::hook();
        room.take(&added.join(GAP));
        room.take(GAP);
        let roomy = roomy.filter(|roomy| roomy.room().left() > room.left());
        let most = roomy.as_ref().map_or(room, Roomy::room);
        let told = self
            .beside((text, seen), most, look)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "co hook: no whole function is told");
                let failed = Failed {
                    at: self.company.now(),
                    why: error.to_string(),
                };
                let noted = Kept(&self.home.cache(FAILED)).append(&failed);
                if let Err(error) = noted {
                    tracing::warn!(%error, "co hook: a failed look is not noted");
                }
                Told::Nothing
            });
        match (told, roomy) {
            (Told::Code(code), Some(roomy)) => return roomy.with(&code),
            (Told::Code(code), None) => added.push(code),
            (Told::Name(name), _) => {
                let lines = Lines::of(self.home);
                added.extend(
                    lines.tells_code(self.conversation, &name, |line| room.take(line)),
                );
            }
            (Told::Late, _) => {
                let fits = room.take(Told::LATE);
                added.extend(fits.then(|| Told::LATE.to_owned()));
            }
            (Told::Nothing, _) => {}
        }
        None
    }

    /// What `co hook beside` says of the input `text` with the call `seen`, within `room`, noted as read.
    fn beside(
        &self,
        (text, seen): (&str, &ToolCall),
        mut room: HookRoom,
        look: &PlainCode,
    ) -> Result<Told, Refusal> {
        let mut input: PlainInput = serde_json::from_str(text).map_err(Refusal::of)?;
        input.call = seen.clone();
        let text = serde_json::to_string(&input).map_err(Refusal::of)?;
        let program = env::current_exe().map_err(Refusal::of)?;
        let most = room.left().to_string();
        let mut asked = vec![program.display().to_string()];
        asked.extend(["hook", "beside", "--room", &most].map(str::to_owned));
        asked.extend(look.callers.then(|| "--callers".to_owned()));
        // A hook runs outside the system's lock, and a member's command writes its answer and the clone alike: links, a git
        // folder elsewhere, borrowed objects. So the look reads what such a command may read, and no more.
        let shell = ShellToml::of(self.company.build()).map_err(Refusal::of)?;
        if shell.lock.is_some_and(|lock| lock.on) {
            let lock = LockFolder::of(self.home).map_err(Refusal::of)?;
            asked = lock.holding(asked).map_err(Refusal::of)?;
        }
        // One that is ended leaves its folders behind: they go with this one.
        let folder = tempfile::tempdir().map_err(Refusal::of)?;
        let env = Env::current().with_folder_of_temporary_files(folder.path());
        let command = Command::new(asked, look.within).input(text).env(env);
        let done = System { grace: GRACE }.run(&command);
        if let Err(RunError::Timeout { .. }) = &done {
            let late = Late {
                at: self.company.now(),
                within: look.within.as_millis(),
            };
            let noted = Kept(&self.home.cache(LATE)).append(&late);
            noted.map_err(Refusal::of)?;
            return Ok(Told::Late);
        }
        let done = done.and_then(|done| done.checked()).map_err(Refusal::of)?;
        if done.stdout.is_empty() {
            return Ok(Told::Nothing);
        }
        let Beside {
            read,
            shown,
            text: told,
            knows,
        } = serde_json::from_slice(&done.stdout).map_err(Refusal::of)?;
        let told = told.trim_end();
        let is_shown = !told.is_empty() && room.take(told);
        // What the answer showed is read in any case, what is added only where it has room.
        let marks = read.into_iter().chain(shown.filter(|_| is_shown));
        let transcript = input.transcript_path.map(fs::metadata);
        if let Some(Ok(transcript)) = transcript {
            let length = transcript.len();
            let seen = Seen::of(self.home, self.conversation);
            for mark in marks {
                seen.add(&SeenPart { mark, length }).map_err(Refusal::of)?;
            }
        }
        if is_shown {
            return Ok(Told::Code(told.to_owned()));
        }
        Ok(knows.map_or(Told::Nothing, Told::Name))
    }
}
