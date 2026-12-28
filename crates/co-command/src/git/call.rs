//! A call of git by its words: its own options, its command, and the words after it.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    path::{
        Path,
        PathBuf,
    },
};

use thiserror::Error;

/// git's own options that take the next word as their value.
const VALUED: [&str; 8] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--attr-source",
    "--shallow-file",
];

/// git's own options that say which repository it runs in.
const PLACES: [&str; 3] = ["-C", "--git-dir", "--work-tree"];

/// The options of `git config` that make it a read.
const CONFIG_READS: [&str; 10] = [
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--get-color",
    "--get-colorbool",
    "-l",
    "--list",
    "-h",
    "--help",
];

/// Those that say where it reads or how it prints.
const CONFIG_WAYS: [&str; 16] = [
    "--global",
    "--system",
    "--local",
    "--worktree",
    "--includes",
    "--no-includes",
    "--show-origin",
    "--show-scope",
    "--name-only",
    "-z",
    "--null",
    "--bool",
    "--int",
    "--bool-or-int",
    "--path",
    "--expiry-date",
];

/// The same with their value in the word.
const CONFIG_JOINED: [&str; 4] = ["--file=", "--blob=", "--type=", "--default="];

/// The same with their value in the next word.
const CONFIG_VALUED: [&str; 5] = ["-f", "--file", "--blob", "--type", "--default"];

/// What of `git remote` changes a remote.
const REMOTE_WRITES: [&str; 6] =
    ["add", "rename", "remove", "rm", "set-branches", "set-url"];

/// The commands that no alias takes the place of, but `push` and [`PUSHERS`]: git runs its own command first.
const OWN: [&str; 47] = [
    "add",
    "am",
    "apply",
    "blame",
    "branch",
    "cat-file",
    "check-ignore",
    "checkout",
    "cherry-pick",
    "clean",
    "clone",
    "commit",
    "config",
    "describe",
    "diff",
    "diff-tree",
    "fetch",
    "for-each-ref",
    "gc",
    "grep",
    "hash-object",
    "init",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "merge",
    "merge-base",
    "merge-tree",
    "mv",
    "name-rev",
    "rebase",
    "remote",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "rm",
    "show",
    "show-ref",
    "stash",
    "status",
    "switch",
    "symbolic-ref",
    "tag",
    "worktree",
];

/// The commands that push without a hook.
const PUSHERS: [&str; 3] = ["http-push", "send-pack", "subtree"];

/// git's own options that give a setting for one call.
const SETTINGS: [&str; 2] = ["-c", "--config-env"];
/// The setting that the shim itself gives a push.
const HOOKS: &str = "core.hooksPath=";

/// The words of a call that may hold a sign-in, told by their place alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SignIn {
    /// A setting of git's for this call alone.
    #[error(
        "`-c` gives git a setting for this call alone, which may be a sign-in: write it with `git config` in the clone"
    )]
    Setting,
    /// An address with a sign-in before its host.
    #[error(
        "an address in it holds a sign-in: name the remote, or the address without one"
    )]
    Address,
}

/// The words git gets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCall {
    own: Vec<OsString>,
    command: Option<OsString>,
    rest: Vec<OsString>,
}

/// What a call's command is to the shim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `commit`.
    Commit,
    /// `push`.
    Push,
    /// One of git's own that no alias takes the place of.
    Own,
    /// One that pushes without a hook.
    Pusher,
    /// Any other: git's own, an alias, or a mistyped one, which git may correct.
    Other,
}

/// Whether `word` holds an address with a sign-in: a password, or over HTTP any name, since a token stands there alone.
fn signs_in(word: &str) -> bool {
    let Some((before, after)) = word.split_once("://") else {
        return false;
    };
    let host = after.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('@')
        .is_some_and(|(name, _)| name.contains(':') || before.contains("http"))
}

impl GitCall {
    /// The call of git's `words`. One that ends at an option without its value has no command, as git sees it.
    pub fn of(words: impl IntoIterator<Item = OsString>) -> GitCall {
        let mut call = GitCall::default();
        let mut words = words.into_iter();
        while let Some(word) = words.next() {
            if !word.as_encoded_bytes().starts_with(b"-") {
                call.command = Some(word);
                break;
            }
            let valued = VALUED.iter().any(|option| word == *option);
            call.own.push(word);
            if valued {
                call.own.extend(words.next());
            }
        }
        call.rest = words.collect();
        call
    }

    /// git's own options with their values.
    pub fn own(&self) -> &[OsString] {
        &self.own
    }

    /// The folder git runs it in, started from `cwd`.
    pub fn folder(&self, cwd: &Path) -> PathBuf {
        let mut folder = cwd.to_owned();
        let mut own = self.own.iter();
        while let Some(option) = own.next() {
            if option == "-C" {
                folder.extend(own.next());
            } else if VALUED.iter().any(|valued| option == *valued) {
                own.next();
            }
        }
        folder
    }

    /// Its own options that say which repository it runs in, and no more of it: without those that give a setting.
    pub(crate) fn placed(&self) -> GitCall {
        let mut own = Vec::new();
        let mut options = self.own.iter();
        while let Some(option) = options.next() {
            let valued = VALUED.iter().any(|valued| option == *valued);
            let value = valued.then(|| options.next()).flatten();
            let joined = |place: &&str| {
                option
                    .as_encoded_bytes()
                    .starts_with(format!("{place}=").as_bytes())
            };
            if option == "--bare"
                || PLACES.iter().any(|place| option == *place || joined(place))
            {
                own.push(option.clone());
                own.extend(value.cloned());
            }
        }
        GitCall {
            own,
            ..GitCall::default()
        }
    }

    /// The command, or an alias; none where git gets options alone.
    pub fn command(&self) -> Option<&OsStr> {
        self.command.as_deref()
    }

    /// The words after the command.
    pub fn rest(&self) -> &[OsString] {
        &self.rest
    }

    /// What in its words may be a sign-in, which no file and no list may hold.
    pub fn sign_in(&self) -> Option<SignIn> {
        let mut own = self.own.iter();
        while let Some(option) = own.next() {
            let valued = VALUED.iter().any(|valued| option == *valued);
            let value = valued.then(|| own.next()).flatten();
            let gives = SETTINGS.iter().any(|setting| option == *setting)
                || option.as_encoded_bytes().starts_with(b"--config-env=");
            let is_hooks = value.is_some_and(|value| {
                value.as_encoded_bytes().starts_with(HOOKS.as_bytes())
            });
            if gives && !is_hooks {
                return Some(SignIn::Setting);
            }
        }
        let mut words = self.rest.iter().map(|word| word.to_string_lossy());
        words.any(|word| signs_in(&word)).then_some(SignIn::Address)
    }

    /// The call with `hooks` as the folder of its hooks, behind git's other options, where it wins over each of them.
    pub(crate) fn with_hooks(mut self, hooks: &Path) -> GitCall {
        let mut setting = OsString::from(HOOKS);
        setting.push(hooks);
        self.own.extend(["-c".into(), setting]);
        self
    }

    /// The same call with `rest` after its command.
    pub(crate) fn with_rest(self, rest: Vec<OsString>) -> GitCall {
        GitCall { rest, ..self }
    }

    /// `command` with the words `rest` and its own options, but for the folder that it changes to: it starts there.
    pub(crate) fn elsewhere(&self, command: &str, rest: Vec<OsString>) -> GitCall {
        let mut own = Vec::new();
        let mut options = self.own.iter();
        while let Some(option) = options.next() {
            let valued = VALUED.iter().any(|valued| option == *valued);
            let value = valued.then(|| options.next()).flatten();
            if option != "-C" {
                own.push(option.clone());
                own.extend(value.cloned());
            }
        }
        GitCall {
            own,
            command: Some(command.into()),
            rest,
        }
    }

    /// Its words, as git gets them.
    pub fn words(&self) -> impl Iterator<Item = &OsString> {
        self.own.iter().chain(&self.command).chain(&self.rest)
    }

    /// What its command is; none without one.
    pub(crate) fn kind(&self) -> Option<Kind> {
        let command = self.command()?;
        let among = |commands: &[&str]| commands.iter().any(|one| command == *one);
        Some(match command.to_str() {
            Some("commit") => Kind::Commit,
            Some("push") => Kind::Push,
            _ if among(&OWN) => Kind::Own,
            _ if among(&PUSHERS) => Kind::Pusher,
            _ => Kind::Other,
        })
    }

    /// Whether a word may leave the hooks out: git takes each beginning of `--no-verify` that is no other option's too.
    pub fn skips_hooks(&self) -> bool {
        self.rest
            .iter()
            .any(|word| word.as_encoded_bytes().starts_with(b"--no-veri"))
    }

    /// Whether it changes a setting or a remote. A word of `config` that is not known counts as a change.
    pub(crate) fn writes_settings(&self) -> bool {
        match self.command().and_then(OsStr::to_str) {
            Some("remote") => self.writes_remote(),
            Some("config") => self.writes_config(),
            _ => false,
        }
    }

    fn writes_remote(&self) -> bool {
        let first = self
            .rest
            .iter()
            .find(|word| !word.as_encoded_bytes().starts_with(b"-"));
        first.is_some_and(|first| REMOTE_WRITES.iter().any(|write| first == *write))
    }

    fn writes_config(&self) -> bool {
        match self.rest.first().and_then(|word| word.to_str()) {
            Some("get" | "list") => return false,
            Some("edit") => return true,
            _ => {}
        }
        let (mut asks, mut names) = (false, 0);
        let mut words = self.rest.iter();
        while let Some(word) = words.next() {
            let among = |options: &[&str]| options.iter().any(|option| word == *option);
            let bytes = word.as_encoded_bytes();
            if among(&CONFIG_READS) {
                asks = true;
            } else if among(&CONFIG_VALUED) {
                words.next();
            } else if bytes.starts_with(b"-") {
                let joined = CONFIG_JOINED
                    .iter()
                    .any(|option| bytes.starts_with(option.as_bytes()));
                if !joined && !among(&CONFIG_WAYS) {
                    return true;
                }
            } else {
                names += 1;
            }
        }
        !asks && names > 1
    }
}
