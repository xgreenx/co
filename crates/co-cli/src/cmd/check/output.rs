//! What a cargo command and a test program printed, told apart: the compiler's errors, the failed tests' own text, the
//! counts, and cargo's words.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;

use cargo_metadata::diagnostic::DiagnosticLevel;
use cargo_metadata::{Message, TargetKind};
use co_core::Done;

/// How many columns cargo right-aligns the word of a progress line in, such as `   Compiling`.
const PROGRESS: usize = 12;

/// A cargo command's output, told apart.
pub(crate) struct Output {
    /// Standard error: cargo's progress and its own errors, and what doc tests wrote there.
    stderr: String,
    /// The compiler's errors, each once: a library and its tests give the same ones.
    pub(crate) errors: Vec<String>,
    /// Every message of the compiler, as it prints it.
    messages: String,
    /// Standard output without cargo's JSON lines: rustfmt's file names, or the doc tests' own text.
    pub(crate) text: String,
    /// The test programs it built, in cargo's order.
    pub(crate) programs: Vec<Built>,
    /// The code it failed with; none when it exited 0.
    pub(crate) failed: Option<u8>,
}

/// A test program cargo built.
pub(crate) struct Built {
    pub(crate) path: String,
    /// Its crate's manifest.
    pub(crate) manifest: PathBuf,
    /// The arguments that name it in its crate: `--lib`, `--test check`.
    pub(crate) target: String,
}

/// The code `done` failed with, 128 and its number for a signal, as sh gives it; none when it exited 0.
fn failure(done: &Done) -> Option<u8> {
    (!done.succeeded()).then(|| {
        let code = done.code.or(done.signal.map(|signal| 128 + signal));
        code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1)
    })
}

/// All of it, as cargo prints it to a person.
impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}{}", self.stderr, self.messages, self.text)
    }
}

impl Output {
    /// The output of `done`, a cargo command run with `--message-format=json`, or `cargo fmt`, which has no messages.
    pub(crate) fn of(done: &Done) -> Output {
        let mut output = Output {
            stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
            errors: Vec::new(),
            messages: String::new(),
            text: String::new(),
            programs: Vec::new(),
            failed: failure(done),
        };
        let mut seen = HashSet::new();
        for line in String::from_utf8_lossy(&done.stdout).lines() {
            match serde_json::from_str::<Message>(line) {
                Ok(Message::CompilerMessage(said)) => {
                    let text = said.message.rendered.unwrap_or(said.message.message);
                    output.messages.push_str(&text);
                    let error = matches!(said.message.level, DiagnosticLevel::Error | DiagnosticLevel::Ice);
                    if error && seen.insert(text.clone()) {
                        output.errors.push(text);
                    }
                }
                Ok(Message::CompilerArtifact(built)) => {
                    if let Some(path) = built.executable.filter(|_| built.profile.test) {
                        let target = match built.target.kind.first() {
                            Some(TargetKind::Test) => format!("--test {}", built.target.name),
                            Some(TargetKind::Bin) => format!("--bin {}", built.target.name),
                            Some(TargetKind::Example) => format!("--example {}", built.target.name),
                            Some(TargetKind::Bench) => format!("--bench {}", built.target.name),
                            _ => "--lib".to_owned(),
                        };
                        output.programs.push(Built {
                            path: path.into_string(),
                            manifest: built.manifest_path.into_std_path_buf(),
                            target,
                        });
                    }
                }
                Ok(Message::BuildScriptExecuted(_) | Message::BuildFinished(_)) => {}
                _ => {
                    output.text.push_str(line);
                    output.text.push('\n');
                }
            }
        }
        output
    }

    /// Everything on standard error but cargo's progress.
    pub(crate) fn words(&self) -> String {
        let lines: Vec<&str> = self.stderr.lines().filter(|line| !is_progress(line)).collect();
        lines.join("\n")
    }
}

/// Whether `line` is one of cargo's progress lines, its first word right-aligned: `   Compiling co-core v0.1.0`.
fn is_progress(line: &str) -> bool {
    line.split_at_checked(PROGRESS).is_some_and(|(word, rest)| {
        let word = word.trim_start();
        rest.starts_with(' ')
            && word.starts_with(|first: char| first.is_ascii_uppercase())
            && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    })
}

/// `text`, a run's lines, without those of tests that passed or were ignored.
pub(crate) fn unpassed(text: &str) -> String {
    let passed =
        |line: &&str| line.starts_with("test ") && (line.ends_with(" ... ok") || line.contains(" ... ignored"));
    let lines: Vec<&str> = text.lines().filter(|line| !passed(line)).collect();
    lines.join("\n").trim().to_owned()
}

/// A test program that ended.
pub(crate) struct Program {
    /// Cargo's arguments that run it again, such as `-p co-core --lib`.
    target: String,
    /// What it wrote to standard output: libtest's lines, the failed tests' own output among them.
    text: String,
    /// What it wrote to standard error.
    stderr: String,
    /// The signal that ended it.
    signal: Option<i32>,
    /// The code it failed with; none when it exited 0.
    pub(crate) failed: Option<u8>,
    /// The counts of its result; none when it ended without one, as a crash does.
    pub(crate) counts: Option<Counts>,
}

/// The code libtest exits with when a test failed.
const TEST_FAILED: i32 = 101;

impl Program {
    pub(crate) fn of(target: String, done: &Done) -> Program {
        let text = String::from_utf8_lossy(&done.stdout).into_owned();
        // A failed test can print another run's result, but libtest's own comes last, and only from a program that
        // ended by itself.
        let result = text.lines().rev().find_map(|line| line.strip_prefix(RESULT));
        let ended = matches!(done.code, Some(0 | TEST_FAILED));
        Program {
            counts: result.filter(|_| ended).and_then(Counts::of),
            failed: failure(done),
            signal: done.signal,
            stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
            target,
            text,
        }
    }

    /// Its failed tests' own output, or, of one that ended without a result, all it wrote but the tests that passed;
    /// none when it passed.
    pub(crate) fn failure(&self) -> Option<String> {
        self.failed?;
        if self.counts.is_none() {
            let signal = self
                .signal
                .map_or(String::new(), |signal| format!(" by signal {signal}"));
            let (text, stderr) = (unpassed(&self.text), self.stderr.trim());
            return Some(format!("tests of `{}` died{signal}:\n{text}\n{stderr}", self.target));
        }
        let own = |text: &str| {
            let (_, text) = text.split_once("\nfailures:\n")?;
            Some(text.rsplit_once("\nfailures:\n")?.0.trim().to_owned())
        };
        let report = own(&self.text).unwrap_or_else(|| unpassed(&self.text));
        Some(format!("tests of `{}` failed:\n{report}", self.target))
    }
}

/// All it wrote, under its name.
impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\n{}\n{}{}", self.target, self.text, self.stderr)
    }
}

/// What libtest's result line starts with.
const RESULT: &str = "test result: ";

/// How many tests passed, failed and were ignored.
#[derive(Default)]
pub(crate) struct Counts {
    passed: usize,
    failed: usize,
    ignored: usize,
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Counts {
            passed,
            failed,
            ignored,
        } = self;
        write!(f, "{passed} passed, {failed} failed, {ignored} ignored")
    }
}

impl Counts {
    /// The counts of a result line after its `test result: `: `ok. 4 passed; 0 failed; 1 ignored; 0 measured; …`. None
    /// where it lacks one of them.
    fn of(result: &str) -> Option<Counts> {
        let (_, counts) = result.split_once(". ")?;
        let count = |what: &str| {
            counts
                .split("; ")
                .find_map(|part| part.strip_suffix(what)?.trim_end().parse().ok())
        };
        Some(Counts {
            passed: count("passed")?,
            failed: count("failed")?,
            ignored: count("ignored")?,
        })
    }

    /// The counts of every result in `text`, added up.
    pub(crate) fn in_all(text: &str) -> Counts {
        let mut all = Counts::default();
        let results = text.lines().filter_map(|line| line.strip_prefix(RESULT));
        for counts in results.filter_map(Counts::of) {
            all.add(&counts);
        }
        all
    }

    pub(crate) fn add(&mut self, more: &Counts) {
        self.passed += more.passed;
        self.failed += more.failed;
        self.ignored += more.ignored;
    }
}
