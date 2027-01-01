//! gh as its shim reads it: aliases and extensions, reads and writes, and the repository a write names.

use std::{
    collections::BTreeMap,
    sync::LazyLock,
};

use co_core::{
    Env,
    Kind,
    Repo,
    pattern,
};
use co_github::CountedCall;
use regex::Regex;

use super::{
    Shim,
    ShimEnv,
    ShimError,
    verbs::{
        GH_COMMANDS,
        verbs,
    },
};
use crate::{
    args::{
        ApiArgs,
        GhArgs,
    },
    ghapp::Scope,
    python::Pattern,
};
use co_shlex::{
    LexError,
    Lexer,
};

/// gh commands that only read, by command and subcommand (None: every subcommand). Every other gh command writes,
/// and a member's write runs with the App's token (build/app.md).
const GH_READS: [(&str, Option<&[&str]>); 22] = [
    (
        "pr",
        Some(&["view", "list", "diff", "checks", "status", "checkout"]),
    ),
    ("issue", Some(&["view", "list", "status"])),
    ("repo", Some(&["view", "list", "clone"])),
    ("release", Some(&["view", "list", "download"])),
    ("run", Some(&["view", "list", "watch", "download"])),
    ("workflow", Some(&["view", "list"])),
    ("label", Some(&["list"])),
    ("cache", Some(&["list"])),
    ("ruleset", Some(&["view", "list", "check"])),
    ("rs", Some(&["view", "list", "check"])),
    ("gist", Some(&["view", "list"])),
    ("secret", Some(&["list"])),
    ("variable", Some(&["list", "get"])),
    ("alias", Some(&["list"])),
    ("auth", Some(&["status"])),
    ("config", Some(&["get", "list"])),
    ("org", Some(&["list"])),
    (
        "search",
        Some(&["code", "commits", "issues", "prs", "repos"]),
    ),
    ("status", None),
    ("version", None),
    ("help", None),
    ("completion", None),
];

/// gh commands the App reads whole where it is installed, by command and subcommand. It is not asked for a pull
/// request, an issue or a comment, since it takes a member with a private membership for an outsider, nor for checks,
/// whose commit statuses it may not read, nor for a release, whose drafts it does not see.
const APP_READS: [(&str, &[&str]); 3] = [
    ("run", &["view", "list", "watch", "download"]),
    ("workflow", &["view", "list"]),
    ("pr", &["diff"]),
];

/// The REST routes of one repository the App reads whole, as [`APP_READS`] says for the commands.
static APP_ROUTE: LazyLock<Regex> = pattern!(
    r"(?x)^repos/[\w.-]+/[\w.-]+/(?:
        commits(?:/[^/]+)? | compare/.+ | contents(?:/.*)? | git/.+ | tags | pulls/\d+/(?:files|commits)
        | actions/(?:runs|jobs|workflows|artifacts)(?:/.*)?
    )$"
);

/// A link to a repository on GitHub, whole, in each form gh takes.
static REPO_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Pattern::new(
        r"(?i:https?://(?:www\.)?github\.com)/([\w.-]+/[\w.-]+?)(?:\.git)?(?:[/?#].*)?",
    )
    .plain(true)
});

/// A REST route of one repository, whole.
static REPO_ROUTE: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"repos/([\w.-]+/[\w.-]+)(?:/.*)?").plain(true));

/// The route a pull request is opened at, whatever names the repository.
static PULLS_ROUTE: LazyLock<Regex> =
    pattern!(r"(?i)^(?:repos/[^/]+/[^/]+|repositories/[^/]+)/pulls$");

/// The route a pull request is edited at, whatever names the repository.
static PULL_ROUTE: LazyLock<Regex> =
    pattern!(r"(?i)^(?:repos/[^/]+/[^/]+|repositories/[^/]+)/pulls/[^/]+$");

/// The routes that merge a pull request, or a branch without one, whatever names the repository.
static MERGE_ROUTE: LazyLock<Regex> = pattern!(
    r"(?i)^(?:repos/([^/]+/[^/]+)|repositories/[^/]+)/(?:pulls/[^/]+/merge|merges)$"
);

/// The flags of `gh pr merge` that take no value; `-d`, `-m`, `-r` and `-s` are the short ones.
const MERGE_BARE: [&str; 7] = [
    "--admin",
    "--auto",
    "--delete-branch",
    "--disable-auto",
    "--merge",
    "--rebase",
    "--squash",
];

/// The gh commands that do an act a member's doer is named for, by command and verb (None: every verb that writes). A
/// review is none: it may approve, and its login is that of every other write.
const DOES: [(&str, Option<&str>, Doing); 6] = [
    ("pr", Some("merge"), Doing::Act(Kind::Merge)),
    ("workflow", Some("run"), Doing::Act(Kind::Apply)),
    ("run", Some("rerun"), Doing::Act(Kind::Apply)),
    ("release", None, Doing::Act(Kind::Release)),
    ("pr", Some("comment"), Doing::Comment),
    ("issue", Some("comment"), Doing::Comment),
];

/// The gh commands that write on issues and pull requests alone, by command and verbs. `gh pr ready` is none: GitHub
/// has it change a branch's request only for a login that writes code.
const TALKS: [(&str, &[&str]); 3] = [
    (
        "pr",
        &[
            "create", "edit", "comment", "review", "close", "reopen", "lock", "unlock",
        ],
    ),
    (
        "issue",
        &[
            "create", "edit", "comment", "close", "reopen", "pin", "unpin", "lock",
            "unlock", "delete",
        ],
    ),
    ("label", &["create", "edit", "delete", "clone"]),
];

/// What a gh call that writes does, where the company names who does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    /// An act.
    Act(Kind),
    /// A comment.
    Comment,
}

/// A `$1` in a gh alias.
static ALIAS_ARGUMENT: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"\$[0-9]").plain(false));

/// gh's configuration keys at 2.87, as `gh config --help` lists them. A host's other keys, such as `oauth_token` in
/// `hosts.yml`, may hold the owner's credential.
const GH_CONFIG_KEYS: [&str; 11] = [
    "git_protocol",
    "editor",
    "prompt",
    "prefer_editor_prompt",
    "pager",
    "http_unix_socket",
    "browser",
    "color_labels",
    "accessible_colors",
    "accessible_prompter",
    "spinner",
];

/// A gh call that prints, writes or drops the owner's credential, and the form of its command that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialCall {
    /// The call, as the refusal names it.
    pub form: String,
    /// What runs in its place.
    pub runs: &'static str,
}

/// A gh call: its arguments, and the command and the verb gh runs them under.
#[derive(Clone, Copy, Debug)]
pub struct GhCall<'a> {
    args: &'a [String],
    /// Where the command stands in the arguments.
    command: Option<usize>,
    /// Where the verb stands, for a command that takes one.
    verb: Option<usize>,
}

impl<'a> GhCall<'a> {
    /// The call `args` make; gh's flags stand after the verb, and one before it is refused. `-R`, `--repo` and
    /// `--help` may stand there, and `--version` before the command.
    pub fn of(args: &'a [String]) -> Result<GhCall<'a>, ShimError> {
        let command = GhCall::word(args, 0)?;
        let verb = match command {
            Some(at) if verbs(&args[at]).is_some() => GhCall::word(args, at + 1)?,
            _ => None,
        };
        Ok(GhCall {
            args,
            command,
            verb,
        })
    }

    /// Where the first word from `at` on stands; None when only flags that may stand before it are left.
    fn word(args: &[String], mut at: usize) -> Result<Option<usize>, ShimError> {
        let leads = at == 0;
        while let Some(arg) = args.get(at) {
            at += match arg.as_str() {
                "-R" | "--repo" => 2,
                "--help" => 1,
                "--version" if leads => 1,
                repo if repo.starts_with("-R") || repo.starts_with("--repo=") => 1,
                flag if flag.is_empty() || flag.starts_with('-') => {
                    let name = flag.split('=').next().unwrap_or(flag);
                    return Err(ShimError::EarlyFlag(name.to_owned()));
                }
                _ => return Ok(Some(at)),
            };
        }
        Ok(None)
    }

    /// Where the command and the verbs stand up to the first that is none of gh's own, which may be an alias; None when
    /// all are gh's own.
    fn stranger(self) -> Result<Option<Vec<usize>>, ShimError> {
        let (mut at, mut own) = (self.command, &GH_COMMANDS[..]);
        let (mut path, mut name) = (Vec::new(), String::new());
        while let Some(stands) = at {
            path.push(stands);
            let word = self.args[stands].as_str();
            if !own.contains(&word) {
                return Ok(Some(path));
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
            let Some(next) = verbs(&name) else {
                return Ok(None);
            };
            (at, own) = (GhCall::word(self.args, stands + 1)?, next);
        }
        Ok(None)
    }

    /// Each repository a `-R` may name, alone or in a run of short flags such as `-dR`, one that may be another flag's
    /// value included.
    pub(crate) fn repos(self) -> impl Iterator<Item = &'a str> {
        self.args.iter().enumerate().filter_map(|(at, arg)| {
            let attached = match arg.strip_prefix("--") {
                Some(long) => long.strip_prefix("repo")?,
                None => arg.strip_prefix('-')?.split_once('R')?.1,
            };
            match attached.strip_prefix('=').unwrap_or(attached) {
                "" => self.args.get(at + 1).map(String::as_str),
                repo => Some(repo),
            }
        })
    }

    /// Whether a `-R` follows a flag whose value it may be; only a merge's flags without a value are known.
    pub(crate) fn doubts_repo(self) -> bool {
        self.args.windows(2).any(|pair| {
            let [flag, repo] = pair else {
                return false;
            };
            let bare = MERGE_BARE.contains(&flag.as_str())
                || flag
                    .strip_prefix('-')
                    .is_some_and(|run| run.chars().all(|c| "dmrs".contains(c)));
            flag.starts_with('-')
                && !flag.contains('=')
                && !(bare && self.merges())
                && (repo.starts_with("-R") || repo.starts_with("--repo"))
        })
    }

    /// The call's arguments, all of them.
    pub(crate) fn args(self) -> &'a [String] {
        self.args
    }

    /// The command, such as `pr`; None for `gh --help` and the like.
    pub(crate) fn command(self) -> Option<&'a str> {
        self.command.map(|at| self.args[at].as_str())
    }

    /// The verb, such as `view`; None where the command takes none or the call names none.
    pub(crate) fn verb(self) -> Option<&'a str> {
        self.verb.map(|at| self.args[at].as_str())
    }

    /// The arguments before the verb and those after it; all of them stand before one that the call lacks.
    pub(crate) fn around_verb(self) -> (&'a [String], &'a [String]) {
        let at = self.verb.unwrap_or(self.args.len());
        let after = self.args.get(at + 1..).unwrap_or_default();
        (&self.args[..at], after)
    }

    /// The arguments after the command.
    fn after_command(self) -> &'a [String] {
        self.command.map_or(&[], |at| &self.args[at + 1..])
    }

    /// Whether the call only reads: a command on the reads list, or `gh api` without a write.
    pub fn reads(self) -> bool {
        let Some(command) = self.command() else {
            // gh, gh --version, gh --help
            return true;
        };
        if command == "api" {
            return !ApiArgs(self.after_command()).writes();
        }
        match GH_READS.iter().find(|(name, _)| *name == command) {
            None => false,
            Some((_, None)) => true,
            Some((_, Some(reads))) => {
                self.verb().is_some_and(|verb| reads.contains(&verb))
            }
        }
    }

    /// What it asks of GitHub, as it is counted: an `api` call's route, else the command and its verb.
    fn asked(self) -> Option<CountedCall> {
        match self.command()? {
            "api" => ApiArgs(self.after_command()).asked(),
            command => {
                let words = [Some(command), self.verb()];
                Some(CountedCall::by(
                    &words.into_iter().flatten().collect::<Vec<_>>(),
                ))
            }
        }
    }

    /// Whether the call reads what the App sees whole, where it is installed.
    pub(crate) fn app_reads(self) -> bool {
        if self.command() == Some("api") {
            let route = ApiArgs(self.after_command()).route();
            return route.is_some_and(|route| APP_ROUTE.is_match(&route));
        }
        APP_READS.iter().any(|(command, verbs)| {
            self.command() == Some(*command)
                && self.verb().is_some_and(|v| verbs.contains(&v))
        })
    }

    /// The account whose repositories a `gh search` names by `--owner`, the first where it names several.
    pub(crate) fn searches(self) -> Option<&'a str> {
        let mut args = self
            .after_command()
            .iter()
            .filter(|_| self.command() == Some("search"));
        while let Some(arg) = args.next() {
            if let Some(owners) = arg.strip_prefix("--owner") {
                let owners = match owners.strip_prefix('=') {
                    Some(owners) => owners,
                    None => args.next()?,
                };
                return owners.split(',').next();
            }
        }
        None
    }

    /// The `gh auth` form the call is when it prints, writes or drops the owner's credential: every form but `gh auth
    /// status` without a token flag.
    pub fn credential_form(self) -> Option<CredentialCall> {
        match self.command() {
            Some("auth") => {
                let verb = self.verb();
                if verb == Some("status") && !self.shows_token() {
                    return None;
                }
                let form = match verb {
                    Some("status") => "gh auth status with a token flag".to_owned(),
                    Some(verb) => format!("gh auth {verb}"),
                    None => "gh auth".to_owned(),
                };
                Some(CredentialCall {
                    form,
                    runs: "`gh auth status`",
                })
            }
            Some("config") => {
                let words = self.config_words();
                match words.as_slice() {
                    ["list"] => None,
                    ["get", key, ..] if GH_CONFIG_KEYS.contains(key) => None,
                    named => Some(CredentialCall {
                        form: ["gh", "config"]
                            .iter()
                            .chain(named.iter().take(2))
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" "),
                        runs: "`gh config list`, or `gh config get` of a key `gh config --help` names,",
                    }),
                }
            }
            _ => None,
        }
    }

    /// The words of a `gh config` call after `config`, as gh's flag parser reads them after the verb: `-h`
    /// and `--host` take the next argument as their value, and every argument after `--` is a word.
    fn config_words(self) -> Vec<&'a str> {
        let mut rest = self.after_command().iter();
        let mut words = Vec::new();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--" => words.extend(rest.by_ref().map(String::as_str)),
                "-h" | "--host" => {
                    rest.next();
                }
                flag if flag.starts_with('-') => {}
                word => words.push(word),
            }
        }
        words
    }

    /// Whether an argument asks `gh auth status` for the token: `--show-token`, or `t` among short flags before `-h`
    /// takes the rest as its value.
    fn shows_token(self) -> bool {
        self.args.iter().any(|arg| {
            if let Some(long) = arg.strip_prefix("--") {
                return long == "show-token" || long.starts_with("show-token=");
            }
            arg.strip_prefix('-').is_some_and(|short| {
                short.chars().take_while(|c| *c != 'h').any(|c| c == 't')
            })
        })
    }

    /// Whether it starts a workflow: `gh workflow run`.
    pub fn starts_workflow(self) -> bool {
        (self.command(), self.verb()) == (Some("workflow"), Some("run"))
    }

    /// Whether the call goes on asking until a run ends, with the token it starts with: `gh run watch`.
    pub(crate) fn watches(self) -> bool {
        self.command() == Some("run") && self.verb() == Some("watch")
    }

    /// What the call does, for a write the company names a doer of: a `gh api` call merges or does none of it.
    pub(crate) fn doing(self) -> Option<Doing> {
        if self.merges_in().is_some() {
            return Some(Doing::Act(Kind::Merge));
        }
        DOES.iter()
            .find(|(command, verb, _)| {
                self.command() == Some(*command)
                    && verb.is_none_or(|v| self.verb() == Some(v))
            })
            .map(|(_, _, doing)| *doing)
    }

    /// What the token of this call, a write, has to allow.
    pub(crate) fn scope(self) -> Scope {
        let talks = TALKS.iter().any(|(command, verbs)| {
            self.command() == Some(command)
                && self.verb().is_some_and(|v| verbs.contains(&v))
        });
        match talks && !self.deletes_branch() {
            true => Scope::Talk,
            false => Scope::Everything,
        }
    }

    /// Whether `gh pr close` may delete the branch too: `-d` may stand among other short flags.
    fn deletes_branch(self) -> bool {
        let deletes = |arg: &String| match arg.strip_prefix("--") {
            Some(long) => long.starts_with("delete-branch"),
            None => arg.starts_with('-') && arg.contains('d'),
        };
        self.command() == Some("pr")
            && self.verb() == Some("close")
            && self.after_command().iter().any(deletes)
    }

    /// The repository of the pull request a `gh api` call merges, which gh takes whatever `GH_REPO` says.
    pub(crate) fn merges_in(self) -> Option<String> {
        if self.command() != Some("api") {
            return None;
        }
        ApiArgs(self.after_command()).merges_in()
    }

    /// Whether the call merges by `gh pr merge`.
    pub(crate) fn merges(self) -> bool {
        self.command() == Some("pr") && self.verb() == Some("merge")
    }

    /// Whether the call only takes back an automatic merge. With any other flag than the repository's it may merge, since
    /// `--disable-auto` can be that flag's value.
    pub(crate) fn stops_auto_merge(self) -> bool {
        let mut flags = self.args.iter().filter(|word| word.starts_with('-'));
        self.merges()
            && self.args.iter().any(|word| word == "--disable-auto")
            && flags
                .all(|flag| ["--disable-auto", "-R", "--repo"].contains(&flag.as_str()))
    }

    /// Each repository the words of the call may name, beside the one it is taken to write to; one of a `-R` as it
    /// stands there, and an address read as no repository whole. A `gh api` call names it in its route alone.
    pub(crate) fn may_name(self) -> Vec<String> {
        if self.command() == Some("api") {
            return Vec::new();
        }
        let named = self.repos().chain(self.strange_links()).map(str::to_owned);
        named.chain(self.links()).collect()
    }

    /// Each argument, and each value of a `-R`, that is an address and no link of [`REPO_LINK`]'s form: gh may read a
    /// repository in it all the same.
    pub(crate) fn strange_links(self) -> impl Iterator<Item = &'a str> {
        let address = |arg: &&str| {
            let scheme = arg
                .split_once("://")
                .map(|(scheme, _)| scheme.to_ascii_lowercase());
            matches!(scheme.as_deref(), Some("http" | "https"))
        };
        let args = self.args.iter().map(String::as_str).chain(self.repos());
        args.filter(address).filter(|arg| !REPO_LINK.is_match(arg))
    }

    /// The repository of each argument that is a github.com link.
    pub(crate) fn links(self) -> impl Iterator<Item = String> + 'a {
        self.args.iter().filter_map(|arg| {
            REPO_LINK.captures(arg).map(|found| found[1].to_lowercase())
        })
    }

    /// The repository that the route of a `gh api` call or a link among the arguments names, in lower case: gh reads
    /// that one, whatever `-R` or `GH_REPO` say.
    pub(crate) fn read_repo(self) -> Option<String> {
        if self.command() == Some("api") {
            let route = ApiArgs(self.after_command()).route()?;
            let found = REPO_ROUTE.captures(&route)?;
            return Some(found[1].to_lowercase());
        }
        if self.command() == Some("repo") {
            let named = self
                .after_command()
                .iter()
                .skip(1)
                .find(|arg| !arg.starts_with('-'));
            return named
                .and_then(|named| GhCall::named(named))
                .map(String::from);
        }
        GhCall::linked_repo(&GhArgs::of(self.args).rest)
    }

    /// The repository a gh write names: `-R`, GH_REPO, a `gh api repos/<owner>/<repo>/…` route or a github.com
    /// link; another REST route as it is, which is no repository; None when gh would take it from the folder.
    pub fn repo(self, env: &Env) -> Option<String> {
        let api = self.command() == Some("api");
        let GhArgs { repo, rest: args } = GhArgs::of(self.args);
        // `gh api` has no `-R`, so there it is another flag's value.
        if let Some(repo) = repo
            .filter(|r| !api && !r.is_empty())
            .or_else(|| env.set("GH_REPO"))
        {
            return Some(repo.to_lowercase());
        }
        if self.graphql() {
            return None;
        }
        if let Some(route) = self.api_route() {
            return Some(match REPO_ROUTE.captures(&route) {
                Some(found) => found[1].to_lowercase(),
                None => route,
            });
        }
        GhCall::linked_repo(&args)
    }

    /// The route of a `gh api` call.
    fn api_route(self) -> Option<String> {
        let api = self.command() == Some("api");
        api.then(|| ApiArgs(self.after_command()).route()).flatten()
    }

    /// The repository in the route of a `gh api` call that merges, as it is written there: gh fills in `{owner}/{repo}`,
    /// and a route that gives the repository's number names none.
    pub(crate) fn merge_route(self) -> Option<String> {
        let route = self.write_route()?;
        let found = MERGE_ROUTE.captures(&route)?;
        Some(found.get(1).map_or("", |name| name.as_str()).to_owned())
    }

    /// The route of a `gh api` call that writes.
    pub(crate) fn write_route(self) -> Option<String> {
        self.api_route()
            .filter(|_| ApiArgs(self.after_command()).writes())
    }

    /// Whether the call opens a pull request over `gh api repos/<owner>/<repo>/pulls`.
    pub(crate) fn posts_pull(self) -> bool {
        let route = self.api_route();
        route.is_some_and(|route| PULLS_ROUTE.is_match(&route))
            && ApiArgs(self.after_command()).writes()
    }

    /// Whether the call edits a pull request over `gh api repos/<owner>/<repo>/pulls/<number>`.
    pub(crate) fn edits_pull(self) -> bool {
        let route = self.api_route();
        route.is_some_and(|route| PULL_ROUTE.is_match(&route))
            && ApiArgs(self.after_command()).writes()
    }

    /// Whether the call is a `gh api graphql`, which names no repository.
    pub(crate) fn graphql(self) -> bool {
        self.api_route()
            .is_some_and(|route| route.eq_ignore_ascii_case("graphql"))
    }

    /// The repository a `-R`, `GH_REPO` or a link names, with github.com before it or without.
    pub(crate) fn named(text: &str) -> Option<Repo> {
        let linked = REPO_LINK.captures(text);
        let text = linked
            .as_ref()
            .map_or(text, |found| found.get(1).map_or(text, |one| one.as_str()));
        text.strip_prefix("github.com/")
            .unwrap_or(text)
            .parse()
            .ok()
    }

    /// The repository of the first link among `args`, in lower case.
    fn linked_repo(args: &[String]) -> Option<String> {
        args.iter()
            .filter(|a| !a.starts_with('-'))
            .find_map(|w| REPO_LINK.captures(w).map(|found| found[1].to_lowercase()))
    }
}

/// gh's arguments once its alias expands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expanded {
    /// The arguments gh runs.
    Args(Vec<String>),
    /// A shell (`!`) alias: gh keeps PATH, so the shell's own gh and git meet their shims.
    Shell,
    /// An extension, by its name.
    Extension(String),
}

/// A gh alias: the text it expands to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhAlias(pub String);

impl GhAlias {
    /// The words the alias gives with `args`, as gh fills it: each argument in turn takes the place of its `$1` in the
    /// text while the text holds a `$`, and the others follow. An argument's own spaces split it there.
    pub fn expand(&self, args: &[String]) -> Result<Vec<String>, ShimError> {
        let mut text = self.0.clone();
        let mut unnamed = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            if text.contains('$') {
                text = text.replace(&format!("${}", i + 1), arg);
            } else {
                unnamed.push(arg.clone());
            }
        }
        if ALIAS_ARGUMENT.is_match(&text) {
            return Err(ShimError::NoArgument(text));
        }
        let mut words =
            Lexer::commented(&text).collect::<Result<Vec<String>, LexError>>()?;
        words.extend(unnamed);
        Ok(words)
    }
}

impl Shim<'_> {
    /// The arguments gh runs once its alias expands, and the alias that one names in turn. An alias may stand in place
    /// of a command or of a verb, never over one of gh's own. A flag before the verb is refused in what an alias
    /// expands to as in the call itself.
    pub fn expand_gh(&self, args: &[String]) -> Result<Expanded, ShimError> {
        let mut args = args.to_vec();
        let mut aliases = None;
        loop {
            let call = GhCall::of(&args)?;
            let Some(path) = call.stranger()? else {
                return Ok(Expanded::Args(args));
            };
            let name = path
                .iter()
                .map(|at| args[*at].as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let mut unused = match aliases.take() {
                Some(unused) => unused,
                None => self.gh_aliases()?,
            };
            // Each alias expands once, so one that names itself ends here as an extension.
            let Some(expansion) = unused.remove(&name) else {
                return Ok(if path.len() == 1 {
                    Expanded::Extension(name)
                } else {
                    Expanded::Args(args)
                });
            };
            if expansion.starts_with('!') {
                return Ok(Expanded::Shell);
            }
            let given: Vec<String> = args
                .iter()
                .enumerate()
                .filter(|(at, _)| !path.contains(at))
                .map(|(_, arg)| arg.clone())
                .collect();
            args = GhAlias(expansion).expand(&given)?;
            aliases = Some(unused);
        }
    }

    /// What `gh <args>` asks of GitHub, an alias read as what it runs; None for a shell alias, whose own gh calls meet the
    /// shim, and for one that asks nothing.
    pub fn asked(&self, args: &[String]) -> Option<CountedCall> {
        match self.expand_gh(args).ok()? {
            Expanded::Args(expanded) => GhCall::of(&expanded).ok()?.asked(),
            Expanded::Extension(_) => GhCall::of(args).ok()?.asked(),
            Expanded::Shell => None,
        }
    }

    /// gh's aliases, from the settings the call itself runs with.
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ShimError> {
        let argv = [self.real, "alias", "list"].map(str::to_owned);
        let done = self.run_as_owner(argv)?;
        let mut aliases = BTreeMap::new();
        for line in String::from_utf8_lossy(&done.stdout).lines() {
            let Some((name, value)) = line.split_once(": ") else {
                continue;
            };
            let value = value.trim();
            let value = match value.strip_prefix('\'').and_then(|v| v.strip_suffix('\''))
            {
                Some(quoted) if value.chars().count() > 1 => quoted.replace("''", "'"),
                _ => value.to_owned(),
            };
            aliases.insert(name.trim().to_owned(), value);
        }
        Ok(aliases)
    }
}
