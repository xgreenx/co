//! gh as its shim reads it: aliases and extensions, reads and writes, and the repository a write names.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use co_core::{Env, pattern};
use regex::Regex;

use super::{Shim, ShimEnv, ShimError};
use crate::args::{ApiArgs, GhArgs};
use crate::python::{Pattern, PyStr};
use co_core::shlex::{LexError, Lexer};

/// gh's own commands and help topics at 2.87 (`gh help`); any other first word is an alias or an extension.
pub const GH_COMMANDS: [&str; 43] = [
    "accessibility",
    "actions",
    "agent-task",
    "alias",
    "api",
    "attestation",
    "auth",
    "browse",
    "cache",
    "codespace",
    "completion",
    "config",
    "copilot",
    "environment",
    "exit-codes",
    "extension",
    "formatting",
    "gist",
    "gpg-key",
    "help",
    "issue",
    "label",
    "licenses",
    "mintty",
    "org",
    "pr",
    "preview",
    "project",
    "reference",
    "release",
    "repo",
    "ruleset",
    "run",
    "search",
    "secret",
    "ssh-key",
    "status",
    "variable",
    "version",
    "workflow",
    "cs",
    "ext",
    "rs",
];

/// gh commands that only read, by command and subcommand (None: every subcommand). Every other gh command writes,
/// and a member's write runs with the App's token (build/app.md).
const GH_READS: [(&str, Option<&[&str]>); 22] = [
    ("pr", Some(&["view", "list", "diff", "checks", "status", "checkout"])),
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
    ("search", None),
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
    r"(?x)^/?repos/[\w.-]+/[\w.-]+/(?:
        commits(?:/[^/?]+)? | compare/[^?]+ | contents(?:/[^?]*)? | git/[^?]+ | tags | pulls/\d+/(?:files|commits)
        | actions/(?:runs|jobs|workflows|artifacts)(?:/[^?]*)?
    )(?:\?.*)?$"
);

/// A link to a repository on GitHub, whole.
static REPO_LINK: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"https://github\.com/([\w.-]+/[\w.-]+?)(?:\.git)?(?:[/?#].*)?").plain(true));

/// A REST route of one repository, whole.
static REPO_ROUTE: LazyLock<Regex> = LazyLock::new(|| Pattern::new(r"repos/([\w.-]+/[\w.-]+)(?:/.*)?").plain(true));

/// The host and API prefix of a full `gh api` URL.
static API_PREFIX: LazyLock<Regex> = LazyLock::new(|| Pattern::new(r"^https?://[^/]+/(?:api/v3/)?").plain(false));

/// `$1`, `$2` in a gh alias, the number in any script's digits.
static ALIAS_ARGUMENT: LazyLock<Regex> = LazyLock::new(|| Pattern::new(r"\$(\d+)").plain(false));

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

/// The arguments of a gh call, once its alias expands.
#[derive(Clone, Copy, Debug)]
pub struct GhCall<'a>(pub &'a [String]);

impl<'a> GhCall<'a> {
    /// The arguments after the first `api`.
    fn after_api(self) -> &'a [String] {
        let at = self.0.iter().position(|a| a == "api").map_or(self.0.len(), |at| at + 1);
        &self.0[at..]
    }

    /// Whether the call only reads: a command on the reads list, or `gh api` without a write.
    pub fn reads(self) -> bool {
        let GhArgs { rest: args, .. } = GhArgs::of(self.0);
        let words: Vec<&str> = args
            .iter()
            .map(String::as_str)
            .filter(|a| !a.starts_with('-'))
            .collect();
        if words.first() == Some(&"api") {
            return !ApiArgs(GhCall(&args).after_api()).writes();
        }
        let Some(command) = words.first() else {
            // gh, gh --version, gh --help
            return true;
        };
        match GH_READS.iter().find(|(name, _)| name == command) {
            None => false,
            Some((_, None)) => true,
            Some((_, Some(reads))) => words.get(1).is_some_and(|verb| reads.contains(verb)),
        }
    }

    /// Whether the call reads what the App sees whole, where it is installed.
    pub(super) fn app_reads(self) -> bool {
        let GhArgs { rest: args, .. } = GhArgs::of(self.0);
        let mut words = args.iter().map(String::as_str).filter(|a| !a.starts_with('-'));
        let Some(command) = words.next() else {
            return false;
        };
        if command == "api" {
            let route = ApiArgs(GhCall(&args).after_api()).route();
            return route.is_some_and(|route| APP_ROUTE.is_match(&route));
        }
        let verb = words.next().unwrap_or_default();
        let read = |(name, verbs): &(&str, &[&str])| *name == command && verbs.contains(&verb);
        APP_READS.iter().any(read)
    }

    /// The `gh auth` form the call is when it prints, writes or drops the owner's credential: every form but `gh auth
    /// status` without a token flag.
    pub fn credential_form(self) -> Option<CredentialCall> {
        let GhArgs { rest: args, .. } = GhArgs::of(self.0);
        let mut words = args.iter().filter(|a| !a.starts_with('-'));
        match words.next().map(String::as_str) {
            Some("auth") => {
                let verb = words.next();
                if verb.is_some_and(|v| v == "status") && !GhCall(&args).shows_token() {
                    return None;
                }
                let form = match verb {
                    Some(verb) if verb == "status" => "gh auth status with a token flag".to_owned(),
                    Some(verb) => format!("gh auth {verb}"),
                    None => "gh auth".to_owned(),
                };
                Some(CredentialCall {
                    form,
                    runs: "`gh auth status`",
                })
            }
            Some("config") => {
                let words = GhCall(&args).config_words();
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

    /// The words of a `gh config` call after `config`, as gh's flag parser reads them anywhere around the verb: `-h`
    /// and `--host` take the next argument as their value, and every argument after `--` is a word.
    fn config_words(self) -> Vec<&'a str> {
        let mut rest = self.0.iter().skip_while(|a| a.starts_with('-')).skip(1);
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
        self.0.iter().any(|arg| {
            if let Some(long) = arg.strip_prefix("--") {
                return long == "show-token" || long.starts_with("show-token=");
            }
            arg.strip_prefix('-')
                .is_some_and(|short| short.chars().take_while(|c| *c != 'h').any(|c| c == 't'))
        })
    }

    /// Whether the call merges a pull request: `gh pr merge`.
    pub fn merges(self) -> bool {
        let GhArgs { rest: args, .. } = GhArgs::of(self.0);
        let mut words = args.iter().filter(|a| !a.starts_with('-'));
        words.next().is_some_and(|w| w == "pr") && words.next().is_some_and(|w| w == "merge")
    }

    /// The repository of each argument that is a github.com link.
    pub(super) fn links(self) -> impl Iterator<Item = String> + 'a {
        self.0
            .iter()
            .filter_map(|arg| REPO_LINK.captures(arg).map(|found| found[1].to_lowercase()))
    }

    /// The repository a gh write names: `-R`, GH_REPO, a `gh api repos/<owner>/<repo>/…` route or a github.com
    /// link; another REST route as it is, which is no repository; None when gh would take it from the folder.
    pub fn repo(self, env: &Env) -> Option<String> {
        let GhArgs { repo, rest: args } = GhArgs::of(self.0);
        if let Some(repo) = repo.filter(|r| !r.is_empty()).or_else(|| env.set("GH_REPO")) {
            return Some(repo.to_lowercase());
        }
        let words: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
        if words.first().is_some_and(|w| *w == "api")
            && let Some(route) = ApiArgs(GhCall(&args).after_api()).route()
        {
            let route = API_PREFIX.replace(&route, "");
            let route = route.trim_matches('/');
            if route == "graphql" {
                return None;
            }
            return Some(match REPO_ROUTE.captures(route) {
                Some(found) => found[1].to_lowercase(),
                None => route.to_owned(),
            });
        }
        words
            .iter()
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

/// A gh alias: the words it expands to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhAlias(pub Vec<String>);

impl GhAlias {
    /// The alias expanded as Python's `_expand` does: `$1`, `$2` take the arguments they name, `$0` the last one, a
    /// number past them stays as written, and the arguments no number named follow.
    pub fn expand(&self, args: &[String]) -> Result<Vec<String>, ShimError> {
        let mut used = BTreeSet::new();
        let mut out = Vec::with_capacity(self.0.len() + args.len());
        for word in &self.0 {
            let mut expanded = String::new();
            let mut last = 0;
            for found in ALIAS_ARGUMENT.captures_iter(word) {
                let whole = found.get_match();
                expanded.push_str(&word[last..whole.start()]);
                let n = found[1].py_decimal();
                used.extend(n);
                let taken = match n {
                    Some(0) => Some(args.last().ok_or_else(|| ShimError::NoArgument(word.clone()))?),
                    Some(n) => args.get(n - 1),
                    None => None,
                };
                expanded.push_str(taken.map_or(whole.as_str(), String::as_str));
                last = whole.end();
            }
            expanded.push_str(&word[last..]);
            out.push(expanded);
        }
        let unused = args.iter().enumerate().filter(|(i, _)| !used.contains(&(i + 1)));
        out.extend(unused.map(|(_, a)| a.clone()));
        Ok(out)
    }
}

impl Shim<'_> {
    /// The arguments gh runs once its alias expands.
    pub fn expand_gh(&self, args: &[String]) -> Result<Expanded, ShimError> {
        let Some(first) = args.iter().position(|a| !a.starts_with('-')) else {
            return Ok(Expanded::Args(args.to_vec()));
        };
        if GH_COMMANDS.contains(&args[first].as_str()) {
            return Ok(Expanded::Args(args.to_vec()));
        }
        let Some(expansion) = self.gh_aliases()?.remove(&args[first]) else {
            return Ok(Expanded::Extension(args[first].clone()));
        };
        if expansion.starts_with('!') {
            return Ok(Expanded::Shell);
        }
        let words = Lexer::split(&expansion).collect::<Result<Vec<String>, LexError>>()?;
        let mut expanded = args[..first].to_vec();
        expanded.extend(GhAlias(words).expand(&args[first + 1..])?);
        Ok(Expanded::Args(expanded))
    }

    /// gh's aliases from the config this command would read (GH_CONFIG_DIR included).
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ShimError> {
        let done = self.run([self.real, "alias", "list"].map(str::to_owned), Some(self.cwd))?;
        let mut aliases = BTreeMap::new();
        for line in String::from_utf8_lossy(&done.stdout).lines() {
            let Some((name, value)) = line.split_once(": ") else {
                continue;
            };
            let value = value.trim();
            let value = match value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                Some(quoted) if value.chars().count() > 1 => quoted.replace("''", "'"),
                _ => value.to_owned(),
            };
            aliases.insert(name.trim().to_owned(), value);
        }
        Ok(aliases)
    }
}
