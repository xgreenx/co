//! What a gh call writes in the repository of co's own code, which strangers read: the search `build/names.sh` runs on
//! its words and files before gh does, and any name, id or credential it finds stops the call. A search that cannot
//! run stops it too.

use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::PathBuf;

use co_core::company::{PROGRAM_REPOSITORY, REPOSITORY};
use co_core::{Build, Command, CommandRunner, Repo, RepoError, System};

use super::{GhCall, Shim, ShimError, Source, TIMEOUT};
use crate::args::{API_VALUED, Flag};

/// A repository strangers read, and the search each text written there passes.
#[derive(Clone, Debug)]
pub struct Public {
    /// The repository.
    repo: Repo,
    /// The program that searches: `<search> text` reads a text on standard input, exits 0 when it finds nothing and
    /// prints what it finds.
    search: PathBuf,
}

/// The long flags of a gh command that name a file it sends the text of.
const FILES: [&str; 3] = ["--body-file", "--notes-file", "--recover"];

/// The short flags of gh's PR, issue and release commands that take a text, a name or a branch: what follows one in
/// its word is its value.
const VALUED: &str = "abtncBHlpAqRT";

/// The words of a gh call that gh may send, and the files and standard input it reads them from.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sent<'a> {
    /// Every argument but a file's name.
    words: Vec<String>,
    /// What the call reads.
    files: Vec<Source>,
    /// The words of a release, each of which may be a file it uploads.
    uploads: Vec<Upload<'a>>,
}

/// A word of `gh release create` or `upload`, which may be a file it uploads: `file` or `file#label`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Upload<'a>(&'a str);

impl<'a> Upload<'a> {
    /// The words of `call`, a tag and a flag's value among them; none for a call that uploads nothing.
    pub(crate) fn all(call: GhCall<'a>) -> Vec<Upload<'a>> {
        if call.command() != Some("release") || !matches!(call.verb(), Some("create" | "new" | "upload")) {
            return Vec::new();
        }
        let words = call.args().iter().filter(|arg| !arg.starts_with('-'));
        words.map(|word| Upload(word)).collect()
    }

    /// The file's path.
    fn file(self) -> &'a str {
        self.0.split_once('#').map_or(self.0, |(file, _)| file)
    }

    /// What strangers read of it beside its content: the file's name, and the label after it.
    fn name(self) -> &'a str {
        let path = self.file().rfind('/').map_or(0, |slash| slash + 1);
        &self.0[path..]
    }

    /// What it holds.
    fn content(self, shim: &Shim<'_>) -> Content {
        let Some(path) = shim.regular(self.file()) else {
            return Content::NoFile;
        };
        let mut start = Vec::new();
        let read = File::open(&path).and_then(|file| file.take(START).read_to_end(&mut start));
        if read.is_ok() && start.contains(&0) {
            return Content::NoText;
        }
        match fs::read_to_string(path) {
            Ok(text) => Content::Text(text),
            Err(_) => Content::NoText,
        }
    }
}

/// How much of a file is read to tell a program or an archive, which holds a zero byte there.
const START: u64 = 8192;

/// What a word of a release holds as a file.
enum Content {
    /// The word names no file.
    NoFile,
    /// A text.
    Text(String),
    /// Anything else, which no search reads.
    NoText,
}

impl<'a> Sent<'a> {
    /// What `call` sends.
    fn of(call: GhCall<'a>) -> Sent<'a> {
        let fields = matches!(call.command(), Some("api" | "workflow"));
        let mut sent = Sent {
            uploads: Upload::all(call),
            ..Sent::default()
        };
        let mut rest = call.args().iter();
        while let Some(arg) = rest.next() {
            if !arg.starts_with('-') && !sent.uploads.is_empty() {
                // Searched with the uploads, by the name and label strangers read.
            } else if !arg.starts_with('-') || arg == "-" {
                sent.words.push(arg.clone());
            } else if fields {
                sent.field(Flag::of(arg), &mut rest);
            } else if let Some(attached) = Sent::file_flag(arg) {
                let file = attached.or_else(|| rest.next().cloned()).unwrap_or_default();
                sent.files.push(Source::named(file));
            } else {
                sent.words.push(arg.strip_prefix("-R").unwrap_or(arg).to_owned());
            }
        }
        sent
    }

    /// Takes a flag of `gh api` or `gh workflow run`, its value from `rest` where none is attached. `--input x` and
    /// `-F key=@x` read `x`.
    fn field<'b>(&mut self, flag: Flag, rest: &mut impl Iterator<Item = &'b String>) {
        if !API_VALUED.contains(&flag.name.as_str()) {
            self.words.push(flag.name);
            return;
        }
        let value = flag.value.or_else(|| rest.next().cloned()).unwrap_or_default();
        match (flag.name.as_str(), value.split_once("=@")) {
            ("--input", _) => self.files.push(Source::named(value)),
            ("-F" | "--field", Some((key, file))) if !key.contains('=') => {
                self.words.push(key.to_owned());
                self.files.push(Source::named(file.to_owned()));
            }
            _ => self.words.push(value),
        }
    }

    /// The value attached to `arg`, if it is a flag that names a file: one of [`FILES`], or `-F` at the end of a run of
    /// short flags such as `-dF`. None for any other flag.
    fn file_flag(arg: &str) -> Option<Option<String>> {
        if let Some(long) = FILES.iter().find_map(|name| arg.strip_prefix(name)) {
            return match long.strip_prefix('=') {
                Some(file) => Some(Some(file.to_owned())),
                None => long.is_empty().then_some(None),
            };
        }
        if arg.starts_with("--") {
            return None;
        }
        let (flags, file) = arg[1..].split_once('F')?;
        if flags.contains(|c| VALUED.contains(c)) {
            return None;
        }
        let file = file.strip_prefix('=').unwrap_or(file);
        Some((!file.is_empty()).then(|| file.to_owned()))
    }
}

impl Public {
    /// `repo`, whose texts `search` reads.
    pub fn new(repo: Repo, search: impl Into<PathBuf>) -> Public {
        Public {
            repo,
            search: search.into(),
        }
    }

    /// The repository of co's own code, searched by the program in `build`; None while co's code lies in the company's
    /// own repository, whose texts name the company freely.
    pub fn of(build: &Build) -> Result<Option<Public>, RepoError> {
        if PROGRAM_REPOSITORY.eq_ignore_ascii_case(&REPOSITORY) {
            return Ok(None);
        }
        Ok(Some(Public::new(
            PROGRAM_REPOSITORY.parse()?,
            build.path().join("names.sh"),
        )))
    }

    /// Whether a call that writes to `repo` writes here: by its name or its link there, by a repository its `-R` may
    /// name, or by a link of its own.
    pub(super) fn takes(&self, repo: &str, call: GhCall<'_>) -> bool {
        self.repo.named_in(repo)
            || call.repos().any(|named| self.repo.named_in(named))
            || call.links().any(|linked| self.repo.named_in(&linked))
    }
}

impl Shim<'_> {
    /// The line on the files `call` uploads where strangers read them and no search does, as they hold no text.
    pub(crate) fn unsearched(&self, call: GhCall<'_>) -> Option<String> {
        let public = self.public?;
        let mut files = Upload::all(call);
        files.retain(|upload| matches!(upload.content(self), Content::NoText));
        if files.is_empty() {
            return None;
        }
        let repo = call.repo(self.env).or_else(|| self.folder_repo().ok())?;
        let names: Vec<&str> = files.iter().map(|upload| upload.name()).collect();
        public.takes(&repo, call).then(|| {
            format!(
                "strangers read {repo}, and what is no text is not searched: {}",
                names.join(", ")
            )
        })
    }

    /// Refuses `call`, a write to the repository `public`, when the search finds something in what it sends or cannot
    /// run. `input` is the standard input already read, else it is read from `stdin`
    /// where the call takes it; either way
    /// gh reads it from its start.
    pub(super) fn screen(
        &self,
        public: &Public,
        call: GhCall<'_>,
        mut input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<Option<File>, ShimError> {
        let Sent {
            mut words,
            files,
            uploads,
        } = Sent::of(call);
        for upload in uploads {
            let (name, text) = match upload.content(self) {
                Content::NoFile => (upload.0, None),
                Content::Text(text) => (upload.name(), Some(text)),
                Content::NoText => (upload.name(), None),
            };
            words.push(name.to_owned());
            words.extend(text);
        }
        let mut sent = words.join("\n").into_bytes();
        for file in files {
            sent.push(b'\n');
            match file {
                Source::Argument(said) => sent.extend(said.into_bytes()),
                Source::File(name) => {
                    sent.extend(
                        self.body_file(&name)
                            .ok_or_else(|| ShimError::Unsearched(name.clone()))?,
                    );
                }
                Source::Input => {
                    if let Some(kept) = &mut input {
                        kept.read_to_end(&mut sent)?;
                        kept.rewind()?;
                    } else {
                        let (kept, bytes) = Shim::keep(tempfile::tempfile()?, stdin)?;
                        sent.extend(bytes);
                        input = Some(kept);
                    }
                }
            }
        }
        let search = [public.search.display().to_string(), "text".to_owned()];
        let command = Command::new(search, TIMEOUT).env(self.env.clone().real()).input(sent);
        let done = System::default().run(&command)?;
        if done.succeeded() {
            return Ok(input);
        }
        Err(ShimError::Public {
            repo: public.repo.clone(),
            said: String::from_utf8_lossy(&done.stderr).trim().to_owned(),
        })
    }
}
