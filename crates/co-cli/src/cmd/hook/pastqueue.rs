//! A build or a test that a line starts past the queue, though the queue starts it, itself or through a script.

use std::cell::{Cell, RefCell};
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use co_core::pattern;
use co_run::{Lanes, ProgramRun};
use co_usage::shell::{Heredoc, Ran, Script};
use regex::Regex;

use crate::cmd::hook::closed::Text;
use crate::cmd::hook::heard::SHELLS;
use crate::cmd::hook::write::at;

/// A program that a line asks the shell the place of, as `"$(command -v cargo)"`.
static LOOKED_UP: LazyLock<Regex> = pattern!(r"(?:\$\(|`)\s*(?:command -v|which)\s+([\w./-]+)\s*[)`]");

/// A program that starts the command behind its own arguments.
struct Starter {
    name: &'static str,
    /// The letters of its options that take the word after them.
    valued: &'static str,
    /// Its long options that do.
    long: &'static [&'static str],
    /// How many words of its own stand before the command.
    own: usize,
}

const STARTERS: [Starter; 8] = [
    Starter::new("timeout", "ks", &["kill-after", "signal"], 1),
    Starter::new("gtimeout", "ks", &["kill-after", "signal"], 1),
    Starter::new("caffeinate", "tw", &[], 0),
    Starter::new(
        "xargs",
        "EIJLPRSns",
        &["arg-file", "delimiter", "max-args", "max-chars", "max-procs"],
        0,
    ),
    Starter::new("stdbuf", "ioe", &["error", "input", "output"], 0),
    Starter::new("script", "tT", &[], 1),
    Starter::new("rustup", "", &[], 2),
    Starter::new("sudo", "CDRTUghpu", &["chdir", "group", "host", "prompt", "user"], 0),
];
/// A shell's long options that take the word after them.
const SHELL_VALUED: [&str; 2] = ["--init-file", "--rcfile"];
/// Other spellings of what the queue starts, each with the words its settings use.
const SPELLED: [(&[&str], &[&str]); 10] = [
    (&["cargo", "t"], &["cargo", "test"]),
    (&["cargo", "b"], &["cargo", "build"]),
    (&["cargo", "c"], &["cargo", "check"]),
    (&["cargo", "r"], &["cargo", "run"]),
    (&["forge", "t"], &["forge", "test"]),
    (&["forge", "b"], &["forge", "build"]),
    (&["playwright"], &["npx", "playwright"]),
    (&["npm", "exec", "playwright"], &["npx", "playwright"]),
    (&["pnpm", "exec", "playwright"], &["npx", "playwright"]),
    (&["pnpm", "playwright"], &["npx", "playwright"]),
];
/// The endings of a script's file that a shell runs.
const SCRIPTS: [&str; 3] = [".sh", ".bash", ".zsh"];
/// How many scripts are read for one line, those that a script starts included: two may start each other.
const MOST_SCRIPTS: usize = 20;
/// The longest script that is read, in bytes.
const LONGEST: u64 = 1 << 20;
/// Cargo's options before its command that take the word after them.
const VALUED: [&str; 4] = ["--config", "-Z", "-C", "--color"];

/// The first command of a line that belongs into the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastQueue {
    /// Its program and arguments, as the queue's settings spell them.
    command: Vec<String>,
    /// The variables that the line sets for it alone.
    set: Vec<String>,
    /// The script that starts it, as the line names it.
    script: Option<String>,
}

/// What a command starts, read through the programs that start another.
enum Started<'w> {
    /// A line handed to a shell.
    Line(&'w str),
    /// A shell's script, by its path.
    Script(&'w str),
    /// The commands that a shell reads from its input.
    Fed,
    Command(&'w [String]),
}

/// The look for builds in one line and in the scripts behind it.
struct Look<'l> {
    lanes: &'l Lanes,
    home: &'l Path,
    /// How many more scripts are read.
    left: Cell<usize>,
    /// The files that the line itself writes from a heredoc.
    written: RefCell<Vec<Written>>,
}

/// A file that a line writes from a heredoc.
struct Written {
    /// Its path as the line spells it.
    path: String,
    /// The folder that the line starts in.
    folder: PathBuf,
    text: String,
}

impl Written {
    /// Whether it is the script that a command in `folder` names as `script`. A path with a variable in it is known by
    /// its file's name alone.
    fn is(&self, script: &str, home: &Path, folder: &Path) -> bool {
        if self.path.contains('$') {
            return PastQueue::name(&self.path) == PastQueue::name(script);
        }
        let started = at(home, folder, script);
        // The line may go into another folder before it writes, or after.
        [folder, &self.folder]
            .into_iter()
            .any(|from| at(home, from, &self.path) == started)
    }
}

impl Starter {
    const fn new(name: &'static str, valued: &'static str, long: &'static [&'static str], own: usize) -> Starter {
        Starter {
            name,
            valued,
            long,
            own,
        }
    }

    /// The command that `args` start.
    fn command<'w>(&self, args: &'w [String]) -> &'w [String] {
        let mut at = 0;
        while let Some(option) = args.get(at).and_then(|word| word.strip_prefix('-')) {
            let mut letters = option.chars();
            let alone = letters.next().filter(|_| letters.next().is_none());
            let long = option.strip_prefix('-').is_some_and(|name| self.long.contains(&name));
            at += 1 + usize::from(long || alone.is_some_and(|letter| self.valued.contains(letter)));
        }
        let set = args
            .iter()
            .skip(at)
            .take_while(|word| self.name == "sudo" && word.contains('='))
            .count();
        args.get(at + self.own + set..).unwrap_or_default()
    }
}

impl<'w> Started<'w> {
    /// What `words` start; none where a shell only checks how a script reads, or nothing is named.
    fn of(words: &'w [String]) -> Option<Started<'w>> {
        let (program, args) = words.split_first()?;
        let name = PastQueue::name(program);
        if SHELLS.contains(&name) {
            let (mut first, mut inline, mut fed) = (0, false, false);
            while let Some(option) = args.get(first).filter(|arg| arg.starts_with(['-', '+'])) {
                let long = option.starts_with("--");
                if !long && option.starts_with('-') && option.contains('n') {
                    return None;
                }
                inline |= !long && option.contains('c');
                fed |= !long && option.contains('s');
                first += 1 + match long {
                    true => usize::from(SHELL_VALUED.contains(&option.as_str())),
                    false => option.matches(['o', 'O']).count(),
                };
            }
            return match args.get(first) {
                given if inline => given.map(|line| Started::Line(line)),
                Some(script) if !fed => Some(Started::Script(script)),
                _ => Some(Started::Fed),
            };
        }
        if ["source", "."].contains(&name) {
            // Any other file read this way may hold variables that are nobody's to see.
            let script = args.first().filter(|file| Started::is_script(file));
            return script.map(|script| Started::Script(script));
        }
        if let Some(starter) = STARTERS.iter().find(|starter| starter.name == name) {
            return Started::of(starter.command(args));
        }
        Some(match Started::is_script(name) {
            true => Started::Script(program),
            false => Started::Command(words),
        })
    }

    /// Whether the file at `path` has a shell script's ending.
    fn is_script(path: &str) -> bool {
        SCRIPTS.iter().any(|ending| path.ends_with(ending))
    }
}

impl Look<'_> {
    /// The first build in `line`, run in `folder`: its own, one of a script it starts, or one in a `$(…)`.
    fn line(&self, line: &str, folder: &Path) -> Option<PastQueue> {
        let fed = Script::from(line)
            .heredocs
            .into_iter()
            .find_map(|heredoc| self.heredoc(&heredoc, folder));
        // Read again, a heredoc's operator would open one that takes in the commands behind it.
        let line = Ran::unfed(line);
        let line = LOOKED_UP.replace_all(&line, "$1");
        // A variable's value may be text with a build's words in it, so only a script's path is read with it.
        let named = Ran::with_variables(&line, &self.home.to_string_lossy());
        fed.or_else(|| self.own(&line, folder))
            .or_else(|| self.scripts(&named, folder))
            .or_else(|| {
                let inner = Text::Line.inner(&line);
                inner.into_iter().find_map(|inner| self.line(inner.line, folder))
            })
    }

    /// The first build in a heredoc that a shell reads. The text of one that goes to a file is kept for the script that
    /// the file may be.
    fn heredoc(&self, heredoc: &Heredoc, folder: &Path) -> Option<PastQueue> {
        for ran in heredoc.readers() {
            let written = ran.written().into_iter().map(|path| Written {
                path: path.to_owned(),
                folder: folder.to_owned(),
                text: heredoc.body.clone(),
            });
            self.written.borrow_mut().extend(written);
            let words = Look::words(ran);
            if let Some(Started::Fed) = Started::of(&words) {
                return self.line(&heredoc.body, folder);
            }
        }
        None
    }

    /// The first build that `line` itself starts.
    fn own(&self, line: &str, folder: &Path) -> Option<PastQueue> {
        self.each(line, folder, |started, folder| match started {
            // Each time it is a part of what was read before, so this ends.
            Started::Line(line) => self.line(line, folder),
            Started::Command(words) => {
                let command = PastQueue::plain(words);
                self.lanes.queued_only(&command).then(|| PastQueue {
                    command,
                    set: Vec::new(),
                    script: None,
                })
            }
            Started::Script(_) | Started::Fed => None,
        })
    }

    /// The first build of a script that `line` starts.
    fn scripts(&self, line: &str, folder: &Path) -> Option<PastQueue> {
        self.each(line, folder, |started, folder| match started {
            Started::Script(script) => self.script(script, folder),
            Started::Line(_) | Started::Fed | Started::Command(_) => None,
        })
    }

    /// The first that `find` finds among what the commands of `line` start, each with the folder it runs in.
    fn each(
        &self,
        line: &str,
        folder: &Path,
        find: impl Fn(Started<'_>, &Path) -> Option<PastQueue>,
    ) -> Option<PastQueue> {
        let mut folder = folder.to_owned();
        for ran in Ran::all(line) {
            if ran.program == "cd" {
                if let Some(to) = ran.args.first() {
                    folder = at(self.home, &folder, to);
                }
                continue;
            }
            let set = ran.set.clone();
            let words = Look::words(ran);
            if let Some(past) = Started::of(&words).and_then(|started| find(started, &folder)) {
                let set = set.into_iter().chain(past.set).collect();
                return Some(PastQueue { set, ..past });
            }
        }
        None
    }

    /// The program and its arguments, without the files it reads from and writes to.
    fn words(ran: Ran) -> Vec<String> {
        let mut args = ran.args.into_iter();
        let args = iter::from_fn(|| {
            loop {
                let arg = args.next()?;
                if !arg.starts_with(['>', '<']) {
                    return Some(arg);
                }
                if arg.chars().all(|sign| ['>', '<'].contains(&sign)) {
                    args.next();
                }
            }
        });
        iter::once(ran.spelled).chain(args).collect()
    }

    /// The first build of the script at `path`; none in one that the settings leave to be started by hand, or that
    /// does not read.
    fn script(&self, path: &str, folder: &Path) -> Option<PastQueue> {
        self.left.set(self.left.get().checked_sub(1)?);
        if self.lanes.free(&[PastQueue::name(path).to_owned()]) {
            return None;
        }
        // Released before the script is read, which may write files too.
        let written = {
            let files = self.written.borrow();
            let file = files.iter().rfind(|file| file.is(path, self.home, folder));
            file.map(|file| file.text.clone())
        };
        let text = match written {
            Some(text) => text,
            None => Look::text(&at(self.home, folder, path))?,
        };
        let past = self.line(&text, folder)?;
        Some(PastQueue {
            script: Some(path.to_owned()),
            ..past
        })
    }

    /// What the script `file` holds; none where it is no plain file of a script's length.
    fn text(file: &Path) -> Option<String> {
        // A pipe would keep the call waiting.
        let found = fs::metadata(file).ok()?;
        let reads = found.is_file() && found.len() <= LONGEST;
        reads.then(|| fs::read_to_string(file).ok())?
    }
}

impl PastQueue {
    /// What `line`, run in `folder`, starts past the queue whose settings are `lanes`: a shell's own line in it, what
    /// stands in a `$(…)` and a script's commands included.
    pub fn of(lanes: &Lanes, line: &str, home: &Path, folder: &Path) -> Option<PastQueue> {
        let look = Look {
            lanes,
            home,
            left: Cell::new(MOST_SCRIPTS),
            written: RefCell::default(),
        };
        look.line(line, folder)
    }

    /// The name of the file at `path`.
    fn name(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or(path)
    }

    /// `words` as the queue's settings spell them: a program without its folder, and cargo's command right behind it.
    fn plain(words: &[String]) -> Vec<String> {
        let mut words = words.to_vec();
        if let Some((_, name)) = words[0].rsplit_once('/') {
            words[0] = name.to_owned();
        }
        if words[0] == "cargo" {
            words.retain(|word| !word.starts_with('+'));
            let mut verb = 1;
            while words.get(verb).is_some_and(|word| word.starts_with('-')) {
                verb += 1 + usize::from(VALUED.contains(&words[verb].as_str()));
            }
            if verb < words.len() {
                words[1..=verb].rotate_right(1);
            }
            PastQueue::example_first(&mut words);
        }
        if words[0] == "pnpm" {
            if let Some(folder) = words.get(1).and_then(|word| word.strip_prefix("--dir=")) {
                let folder = folder.to_owned();
                words.splice(1..2, ["-C".to_owned(), folder]);
            }
            let within = words
                .get(1)
                .is_some_and(|word| ["--dir", "-C"].contains(&word.as_str()));
            if within {
                words[1] = "-C".to_owned();
            }
            let verb = if within { 3 } else { 1 };
            if words.get(verb..verb + 2).is_some_and(|said| said == ["run", "test"]) {
                words.remove(verb);
            }
        }
        let spelled = SPELLED
            .iter()
            .find(|(said, _)| words.len() >= said.len() && words.iter().zip(*said).all(|(word, said)| word == said));
        if let Some((said, meant)) = spelled {
            words.splice(..said.len(), meant.iter().map(|word| (*word).to_owned()));
        }
        words
    }

    /// Puts the `--example <name>` of a `cargo run` right behind it, where the queue's settings have it.
    fn example_first(words: &mut Vec<String>) {
        if words.get(1).is_none_or(|verb| verb != "run") {
            return;
        }
        let own = words.iter().take_while(|word| *word != "--");
        let Some(at) = own
            .into_iter()
            .position(|word| word == "--example" || word.starts_with("--example="))
        else {
            return;
        };
        if let Some(name) = words[at].strip_prefix("--example=") {
            let name = name.to_owned();
            words.splice(at..=at, ["--example".to_owned(), name]);
        }
        if at + 1 < words.len() {
            words[2..=at + 1].rotate_right(2);
        }
    }
}

impl Display for PastQueue {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(script) = &self.script {
            // Its words may be the script's own variables, which no other line knows.
            let command = self.command.join(" ");
            return write!(
                f,
                "Builds and tests go through the queue here, those of a script too: `{script}` starts `{command}`. Queue \
                 each of its builds by itself, `co run add --task <task> -- <the build>`, and start the rest without them. A \
                 step that builds nothing runs by its own command, as `cargo fmt` does."
            );
        }
        let run = ProgramRun::of(&self.command);
        f.write_str(match run {
            Some(_) => "`cargo run` builds past the queue. Build the program there, in the same folder: `",
            None => "Builds and tests go through the queue here. In the same folder: `",
        })?;
        for set in &self.set {
            // Quoted as a whole it would be a program's name.
            let (name, value) = set.split_once('=').unwrap_or((set, ""));
            write!(f, "{name}={} ", shlex::try_quote(value).unwrap_or_default())?;
        }
        f.write_str("co run add --task <task> -- ")?;
        let queued = run.as_ref().map_or(&self.command, |run| &run.build);
        f.write_str(&shlex::try_join(queued.iter().map(String::as_str)).unwrap_or_default())?;
        f.write_str(match run {
            Some(_) => "`. The message of its end names the program's path: start that yourself, as often as you like.",
            None => "`. It tells you when the run has ended.",
        })?;
        if run.is_none() && queued.starts_with(&["cargo".to_owned(), "build".to_owned()]) {
            f.write_str(" Where you need no program, `cargo check` there is quicker.")?;
        }
        if !self.set.is_empty() {
            f.write_str(" A variable reaches a run on this machine alone, not one that goes to another.")?;
        }
        Ok(())
    }
}
