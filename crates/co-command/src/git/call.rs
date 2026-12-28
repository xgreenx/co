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

    /// The call with `hooks` as the folder of its hooks, behind git's other options, where it wins over each of them.
    pub(crate) fn with_hooks(mut self, hooks: &Path) -> GitCall {
        let mut setting = OsString::from("core.hooksPath=");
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
