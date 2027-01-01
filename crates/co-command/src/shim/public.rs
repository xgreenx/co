//! What a gh call writes in a repository strangers read: its words and files are searched before gh sends them, and any
//! name, id or credential found stops the call. A search that cannot run stops it too.

use std::{
    fs::File,
    io::{
        Read,
        Seek,
    },
    path::Path,
};

use co_core::{
    Build,
    Home,
    Repo,
    RepoError,
    company::PUBLIC_REPOSITORIES,
};
use serde::Deserialize;

use super::{
    GhCall,
    Shim,
    ShimError,
    Source,
    body::Said,
    upload::{
        Content,
        Upload,
    },
};
use crate::{
    args::{
        API_VALUED,
        Flag,
    },
    names::{
        Going,
        Names,
    },
};

/// The repositories strangers read, and the search each text written there passes.
#[derive(Clone, Debug)]
pub struct Public {
    /// The repositories.
    repos: Vec<Repo>,
    /// The company's settings, which hold what names it.
    build: Build,
    /// The owner's home, with their skills and git's settings.
    home: Home,
}

/// The word that starts each GraphQL operation that writes. A document has no other spelling of it: GraphQL reads escapes
/// in its texts alone.
const MUTATION: &str = "mutation";

/// The long flags of a gh command that name a file it sends the text of.
const FILES: [&str; 3] = ["--body-file", "--notes-file", "--recover"];

/// The short flags of gh's PR, issue and release commands that take a text, a name or a branch: what follows one in
/// its word is its value.
const VALUED: &str = "abtncBHlpAqRT";

/// What an edit of a pull request sends as its body.
#[derive(Deserialize)]
struct PullEdit {
    /// The state it gets.
    state: Option<String>,
}

/// The words of a gh call that gh may send, and the files and standard input it reads them from.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sent {
    /// Every argument but a file's name.
    words: Vec<String>,
    /// What the call reads.
    files: Vec<Source>,
    /// What it reads as the whole body of a `gh api` call.
    bodies: Vec<Source>,
}

impl Sent {
    /// What `call` sends.
    fn of(call: GhCall<'_>) -> Sent {
        let fields = matches!(call.command(), Some("api" | "workflow"));
        let uploads = Upload::in_call(call);
        let mut sent = Sent::default();
        let mut rest = call.args().iter();
        while let Some(arg) = rest.next() {
            if !arg.starts_with('-') && uploads {
                // Searched with the uploads, by the name and label strangers read.
            } else if !arg.starts_with('-') || arg == "-" {
                sent.words.push(arg.clone());
            } else if fields {
                sent.field(Flag::of(arg), &mut rest);
            } else if let Some(attached) = Sent::file_flag(arg) {
                let file = attached
                    .or_else(|| rest.next().cloned())
                    .unwrap_or_default();
                sent.files.push(Source::named(file));
            } else {
                sent.words
                    .push(arg.strip_prefix("-R").unwrap_or(arg).to_owned());
            }
        }
        sent
    }

    /// Takes a flag of `gh api` or `gh workflow run`, its value from `rest` where none is attached. `--input x` and
    /// `-F key=@x` read `x`.
    fn field<'a>(&mut self, flag: Flag, rest: &mut impl Iterator<Item = &'a String>) {
        if !API_VALUED.contains(&flag.name.as_str()) {
            self.words.push(flag.name);
            return;
        }
        let value = flag
            .value
            .or_else(|| rest.next().cloned())
            .unwrap_or_default();
        match (flag.name.as_str(), value.split_once("=@")) {
            ("--input", _) => self.bodies.push(Source::named(value)),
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
    /// `repos`, whose texts are searched for the company of `build`, whose owner's home is `home`.
    pub fn new(repos: Vec<Repo>, build: Build, home: Home) -> Public {
        Public { repos, build, home }
    }

    /// Those of the company's settings, searched for the company of `build` and the owner of `home`; none where the
    /// settings list none.
    pub fn of(build: &Build, home: &Home) -> Result<Option<Public>, RepoError> {
        let repos = Public::repos()?;
        Ok((!repos.is_empty()).then(|| Public::new(repos, build.clone(), home.clone())))
    }

    /// The repositories that the company's settings list.
    pub(crate) fn repos() -> Result<Vec<Repo>, RepoError> {
        PUBLIC_REPOSITORIES
            .iter()
            .map(|repo| repo.parse())
            .collect()
    }

    /// Whether a call that writes to `repo` writes in one of them: by its name or its link there, by a repository its
    /// `-R` may name, or by a link of its own.
    pub(crate) fn takes(&self, repo: &str, call: GhCall<'_>) -> bool {
        self.repos.iter().any(|public| {
            public.named_in(repo)
                || call.repos().any(|named| public.named_in(named))
                || call.links().any(|linked| public.named_in(&linked))
        })
    }
}

impl Shim<'_> {
    /// The line on the files `call` uploads where strangers read them and no search does, as they hold no text.
    pub(crate) fn unsearched(&self, call: GhCall<'_>) -> Option<String> {
        let public = self.public?;
        let mut files = Upload::all(call, Path::new(self.cwd));
        files.retain(|upload| matches!(upload.content(self), Content::NoText));
        if files.is_empty() {
            return None;
        }
        let repo = self.repo_of(call)?;
        let names: Vec<&str> = files.iter().map(Upload::name).collect();
        public.takes(&repo, call).then(|| {
            format!(
                "strangers read {repo}, and what is no text is not searched: {}",
                names.join(", ")
            )
        })
    }

    /// Refuses `call`, a write to a repository of `public`, when the search finds something in what it sends or cannot
    /// run. A GraphQL call that nowhere says `mutation` only reads, and shows its words to nobody. `input` is the standard
    /// input already read, else it is read from `stdin` where the call takes it; either way gh reads it from its start.
    pub(crate) fn screen(
        &self,
        public: &Public,
        call: GhCall<'_>,
        input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<Option<File>, ShimError> {
        let (sent, input) = self.sent(call, input, stdin)?;
        let sent = String::from_utf8_lossy(&sent);
        if call.graphql() && !sent.contains(MUTATION) {
            return Ok(input);
        }
        let names = Names::of(&public.build, &public.home, self.env.clone().real())?;
        let finds = names.text(&sent);
        match finds.is_empty() {
            true => Ok(input),
            false => Err(ShimError::Public {
                said: names.told(&finds, Going::Said),
            }),
        }
    }

    /// What `call` sends, its words and files, each text of a JSON body once more as GitHub reads it, and the standard input that gh then reads: `input`, already read, or
    /// what `stdin` holds where the call takes it.
    pub(crate) fn sent(
        &self,
        call: GhCall<'_>,
        mut input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<(Vec<u8>, Option<File>), ShimError> {
        let Sent {
            mut words,
            files,
            bodies,
        } = Sent::of(call);
        for upload in Upload::all(call, Path::new(self.cwd)) {
            let (name, text) = match upload.content(self) {
                Content::NoFile => (upload.word(), None),
                Content::Text(text) => (upload.name(), Some(text)),
                Content::NoText => (upload.name(), None),
            };
            words.push(name.to_owned());
            words.extend(text);
        }
        let mut sent = words.join("\n").into_bytes();
        for file in files {
            sent.push(b'\n');
            sent.extend(self.read(file, &mut input, stdin)?);
        }
        for body in bodies {
            let body = self.read(body, &mut input, stdin)?;
            match Said::of(&body) {
                Ok(Said(texts)) => sent.extend(
                    texts
                        .into_iter()
                        .flat_map(|text| [text.as_bytes(), b"\n"].concat()),
                ),
                // Some routes take a plain text or a file's bytes.
                Err(_) if !call.graphql() && !Said::opens(&body) => {}
                Err(error) => return Err(ShimError::Body(error)),
            }
            sent.push(b'\n');
            sent.extend(body);
        }
        Ok((sent, input))
    }

    /// Whether `call`, an edit of a pull request over `gh api`, opens it again, and the standard input that gh then reads, as
    /// [`Shim::sent`] gives it.
    pub(crate) fn opens_again(
        &self,
        call: GhCall<'_>,
        mut input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<(bool, Option<File>), ShimError> {
        let Sent { words, bodies, .. } = Sent::of(call);
        let mut opens = words.iter().any(|word| word == "state=open");
        for body in bodies {
            let body = self.read(body, &mut input, stdin)?;
            // GitHub refuses a body that is no JSON object.
            let edit = serde_json::from_slice::<PullEdit>(&body).ok();
            opens |= edit.is_some_and(|edit| edit.state.as_deref() == Some("open"));
        }
        Ok((opens, input))
    }

    /// The bytes of `source`; the standard input stays in `input` for gh.
    fn read(
        &self,
        source: Source,
        input: &mut Option<File>,
        stdin: &mut impl Read,
    ) -> Result<Vec<u8>, ShimError> {
        match source {
            Source::Argument(said) => Ok(said.into_bytes()),
            Source::File(name) => {
                self.body_file(&name).ok_or(ShimError::Unsearched(name))
            }
            Source::Input => match input {
                Some(kept) => {
                    let mut bytes = Vec::new();
                    kept.read_to_end(&mut bytes)?;
                    kept.rewind()?;
                    Ok(bytes)
                }
                None => {
                    let (kept, bytes) = Shim::keep(tempfile::tempfile()?, stdin)?;
                    *input = Some(kept);
                    Ok(bytes)
                }
            },
        }
    }
}
