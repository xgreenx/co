//! gh's arguments as gh reads them: the `-R` it names, and whether a `gh api` call writes.

use std::{
    iter,
    sync::LazyLock,
};

use co_core::pattern;
use co_github::CountedCall;
use percent_encoding::percent_decode_str;
use regex::Regex;

use crate::python::Pattern;

/// The REST route that merges a pull request, whole.
static MERGE_ROUTE: LazyLock<Regex> =
    pattern!(r"(?i)^repos/([\w.-]+/[\w.-]+)/pulls/[^/]+/merge$");

/// The host and API prefix of a full `gh api` URL.
static API_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"(?i)^https?://[^/]+/(?:api/v3/)?").plain(false));

/// `gh api`'s options that take a value.
pub(crate) const API_VALUED: [&str; 17] = [
    "-X",
    "--method",
    "-f",
    "--raw-field",
    "-F",
    "--field",
    "--input",
    "-H",
    "--header",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--hostname",
    "--cache",
    "-p",
    "--preview",
];

/// gh's arguments after `gh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GhArgs {
    /// The repo `-R`/`--repo` names, the last one given.
    pub repo: Option<String>,
    /// The other arguments, in order.
    pub rest: Vec<String>,
}

impl GhArgs {
    /// `args` without `-R`/`--repo`, which gh accepts anywhere after `pr` or `release`: `-R o/r`, `-Ro/r`,
    /// `--repo=o/r`.
    pub(crate) fn of(args: &[String]) -> GhArgs {
        let mut repo = None;
        let mut rest = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a == "-R" || a == "--repo" {
                repo = it.next().cloned();
            } else if let Some(value) = a.strip_prefix("--repo=") {
                repo = Some(value.to_owned());
            } else if let Some(value) = a.strip_prefix("-R") {
                repo = Some(value.strip_prefix('=').unwrap_or(value).to_owned());
            } else {
                rest.push(a.clone());
            }
        }
        GhArgs { repo, rest }
    }
}

/// `gh api`'s arguments after `api`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ApiArgs<'a>(pub &'a [String]);

impl ApiArgs<'_> {
    /// The route as GitHub reads it, of the first word that is neither a flag nor a valued flag's value: without the
    /// API's address, the query and the slashes at its ends, the escapes of each step read. An escaped slash stays in its
    /// step, escaped.
    pub(crate) fn route(self) -> Option<String> {
        let mut words = self.words();
        let word = words.find_map(|Flag { name, .. }| {
            (!name.starts_with('-') || name == "-").then_some(name)
        })?;
        let path = API_PREFIX.replace(&word, "");
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let steps = path.trim_matches('/').split('/');
        let steps = steps.map(|step| {
            percent_decode_str(step)
                .decode_utf8_lossy()
                .replace('/', "%2F")
        });
        Some(steps.collect::<Vec<_>>().join("/"))
    }

    /// Its words in their order, a valued flag with its value, any other word by itself.
    fn words(self) -> impl Iterator<Item = Flag> {
        let mut words = self.0.iter();
        iter::from_fn(move || {
            let word = words.next()?;
            let mut flag = match word.starts_with('-') {
                true => Flag::of(word),
                false => Flag {
                    name: word.clone(),
                    value: None,
                },
            };
            if flag.value.is_none() && API_VALUED.contains(&flag.name.as_str()) {
                flag.value = words.next().cloned();
            }
            Some(flag)
        })
    }

    /// The repository of the pull request the call merges, in lower case; None for every other call.
    pub(crate) fn merges_in(self) -> Option<String> {
        if self.method().as_deref() != Some("PUT") {
            return None;
        }
        MERGE_ROUTE
            .captures(&self.route()?)
            .map(|found| found[1].to_lowercase())
    }

    /// Whether the call writes: gh sends POST when fields or input are given without a method, and a route sent
    /// with any method but GET writes.
    pub(crate) fn writes(self) -> bool {
        let method = self.method();
        self.route().is_some() && method.is_some_and(|method| method != "GET")
    }

    /// What it asks of GitHub, as it is counted; None where it names no route.
    pub(crate) fn asked(self) -> Option<CountedCall> {
        let route = self.route()?;
        let query = self.words().find_map(|Flag { name, value }| {
            let is_field =
                matches!(name.as_str(), "-f" | "--raw-field" | "-F" | "--field");
            value.filter(|value| is_field && value.starts_with("query="))
        });
        Some(match (route.as_str(), query, self.method()) {
            ("graphql", Some(query), _) => CountedCall::by(&["api", "graphql", &query]),
            (route, _, Some(method)) if route != "graphql" && method != "GET" => {
                CountedCall::by(&["api", "-X", &method, route])
            }
            (route, ..) => CountedCall::by(&["api", route]),
        })
    }

    /// The method the call names, in upper case, else POST where it sends fields or input; None where gh sends GET.
    fn method(self) -> Option<String> {
        let mut method: Option<String> = None;
        let mut sends = false;
        for Flag { name, value } in self.words() {
            match name.as_str() {
                "-X" | "--method" => {
                    method = Some(value.unwrap_or_default().to_uppercase())
                }
                "-f" | "--raw-field" | "-F" | "--field" | "--input" => sends = true,
                _ => {}
            }
        }
        let method = method.filter(|m| !m.is_empty());
        method.or_else(|| sends.then(|| "POST".to_owned()))
    }
}

/// A `gh api` flag that takes a value, and the value attached to it: `--method=PUT`, `-XPUT`, `-X=PUT`,
/// `-fbase=main`, and combined short flags such as `-iXPUT`, where flags without a value come first and the first
/// one that takes a value takes the rest.
pub(crate) struct Flag {
    /// The flag's name.
    pub(crate) name: String,
    /// Its attached value, None when it takes the next word.
    pub(crate) value: Option<String>,
}

impl Flag {
    /// The flag `arg` gives.
    pub(crate) fn of(arg: &str) -> Flag {
        if arg.starts_with("--") {
            return match arg.split_once('=') {
                Some((name, value)) => Flag {
                    name: name.to_owned(),
                    value: Some(value.to_owned()),
                },
                None => Flag {
                    name: arg.to_owned(),
                    value: None,
                },
            };
        }
        for (at, c) in arg.char_indices().skip(1) {
            let name = format!("-{c}");
            if API_VALUED.contains(&name.as_str()) {
                let rest = &arg[at + c.len_utf8()..];
                let rest = rest.strip_prefix('=').unwrap_or(rest);
                return Flag {
                    name,
                    value: (!rest.is_empty()).then(|| rest.to_owned()),
                };
            }
        }
        Flag {
            name: arg.to_owned(),
            value: None,
        }
    }
}
