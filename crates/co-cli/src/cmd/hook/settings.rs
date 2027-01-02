//! `hook settings`: the part of `.claude/settings.json` that ties a session to co, as Claude Code reads it: each hook
//! with the command it runs, and git's settings as variables. `hook clones`: the file git's settings include.

use std::{
    collections::BTreeMap,
    fmt,
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_command::{
    ghapp::AppConfig,
    git::{
        GitSettings,
        PublicClones,
    },
};
use co_core::{
    Build,
    Compaction,
    ConfigError,
    Refusal,
    company::CHECKOUT,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::{
    Context,
    cmd::{
        hook::post::Event,
        msg::Print as _,
        roles::CHECKOUT as SERVES,
    },
};

/// The settings in a company's main checkout.
pub(crate) const SETTINGS: &str = ".claude/settings.json";
/// Each hook of a session but [`COMPACT`], the one place that names its event.
const LINES: [Line; 9] = [
    Line::on(Event::SessionStart, "shims", 30),
    Line::on(Event::SessionStart, "staff card --hook", 60),
    // A session starts without its topics rather than not at all.
    Line::on(Event::SessionStart, "recall --topics || true", 15),
    Line::on(Event::SessionStart, "roles hook", 120).only("startup"),
    Line::on(Event::UserPromptSubmit, "hook prompt", 10),
    Line::on(Event::PreToolUse, "hook write", 10).only("Write|Edit|MultiEdit"),
    Line::on(Event::PostToolUse, "hook post", 10),
    Line::on(Event::PostToolUseFailure, "hook failed", 10).only("Bash"),
    Line::on(Event::Stop, "hook stop", 30),
];

/// The hook of a company where the conversations of a role, or those of a review, are compacted later than the others'.
const COMPACT: Line = Line::on(Event::PreCompact, "hook compact", 10).only("auto");

/// One hook: what it runs for, and co's arguments.
struct Line {
    event: Event,
    /// The tools, or the ways a session starts, it runs for; every one without it.
    matcher: Option<&'static str>,
    args: &'static str,
    /// How long Claude Code waits for it.
    timeout: Duration,
}

impl Line {
    /// Each hook of the company whose settings `build` holds.
    fn all(build: &Build) -> Result<impl Iterator<Item = &'static Line>, ConfigError> {
        let all = build.compaction(None)?;
        let window = all.map(|all| all.window);
        let own = build.own_compactions()?;
        let is_later = own.values().any(|at| Some(*at) > window)
            || all.is_some_and(|all| all.review > all.window);
        let compact = is_later.then_some(&COMPACT);
        Ok(LINES.iter().chain(compact))
    }

    const fn on(event: Event, args: &'static str, seconds: u64) -> Line {
        Line {
            event,
            matcher: None,
            args,
            timeout: Duration::from_secs(seconds),
        }
    }

    const fn only(self, matcher: &'static str) -> Line {
        Line {
            matcher: Some(matcher),
            ..self
        }
    }

    /// The shell command: co in the main `checkout` under `$HOME`, so that one file serves every machine; what a
    /// startup runs reads the folder the session starts in, so it is that folder's. Exit code 2 of a hook stops the
    /// prompt, the call or the turn, and an unknown subcommand ends in 2, so only a session's start passes co's exit code
    /// on.
    fn command(&self, checkout: &str) -> String {
        match self.starts_up() {
            true => format!("\"$CLAUDE_PROJECT_DIR\"/bin/co {}", self.args),
            false => format!("\"$HOME/{checkout}/bin/co\" {}{}", self.args, self.after()),
        }
    }

    /// The same where `bin/co` is a script that starts `bin/co-current`, the program that `co update` keeps: that program
    /// at once, with the folder it serves in [`CHECKOUT`](crate::cmd::roles::CHECKOUT). It is the main checkout's for a
    /// startup too: in a worktree that file is whatever its branch brings.
    fn direct(&self, checkout: &str) -> String {
        let main = format!("$HOME/{checkout}");
        let serves = if self.starts_up() {
            "$CLAUDE_PROJECT_DIR"
        } else {
            &main
        };
        let (args, after) = (self.args, self.after());
        format!("{SERVES}=\"{serves}\" \"{main}/bin/co-current\" {args}{after}")
    }

    fn starts_up(&self) -> bool {
        self.matcher == Some("startup")
    }

    fn after(&self) -> &'static str {
        match self.event {
            Event::SessionStart => "",
            _ => " || true",
        }
    }
}

/// A hook as `.claude/settings.json` holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Standing {
    event: String,
    matcher: Option<String>,
    /// What it runs; none for a hook of another type than a command.
    command: Option<String>,
    timeout: Option<u64>,
    /// Each other key: one may keep the hook from stopping a call, as `async` does.
    more: Vec<String>,
}

/// A hook of co's, by either command that starts it.
pub(crate) struct Printed {
    /// As `co hook settings` prints it.
    pub(crate) hook: Standing,
    /// With the program of `co update` in place of `bin/co`.
    direct: Standing,
}

impl Printed {
    /// Each hook for the company whose main checkout is `checkout` and whose settings `build` holds.
    pub(crate) fn of(build: &Build, checkout: &str) -> Result<Vec<Printed>, ConfigError> {
        let printed = Line::all(build)?.map(|line| {
            let hook = Standing {
                event: format!("{:?}", line.event),
                matcher: line.matcher.map(str::to_owned),
                command: Some(line.command(checkout)),
                timeout: Some(line.timeout.as_secs()),
                more: Vec::new(),
            };
            let direct = Standing {
                command: Some(line.direct(checkout)),
                ..hook.clone()
            };
            Printed { hook, direct }
        });
        Ok(printed.collect())
    }

    /// Whether `hook` is this one.
    pub(crate) fn is(&self, hook: &Standing) -> bool {
        *hook == self.hook || *hook == self.direct
    }
}

impl fmt::Display for Standing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.event)?;
        if let Some(matcher) = &self.matcher {
            write!(f, " for {matcher}")?;
        }
        write!(f, ": {}", self.command.as_deref().unwrap_or("no command"))?;
        if let Some(seconds) = self.timeout {
            write!(f, ", {seconds} seconds")?;
        }
        match self.more.is_empty() {
            true => Ok(()),
            false => write!(f, ", with {}", self.more.join(", ")),
        }
    }
}

/// The hooks of a `.claude/settings.json`.
#[derive(Deserialize)]
pub(crate) struct Standings {
    #[serde(default)]
    hooks: BTreeMap<String, Vec<Matched>>,
    /// Claude Code runs none of them.
    #[serde(default, rename = "disableAllHooks")]
    pub(crate) off: bool,
    /// The variables it gives a session.
    #[serde(default)]
    pub(crate) env: Variables,
    /// How many characters of a command's output a session shows.
    #[serde(default, rename = "bashOutputMaxChars")]
    pub(crate) output: Option<usize>,
}

/// The variables of a `.claude/settings.json` that co compares.
#[derive(Default, Deserialize)]
pub(crate) struct Variables {
    /// [`Compaction::VARIABLE`].
    #[serde(default, rename = "CLAUDE_CODE_AUTO_COMPACT_WINDOW")]
    pub(crate) window: Option<String>,
    /// [`Printed::VARIABLE`](co_review::reading::Printed::VARIABLE).
    #[serde(default, rename = "CO_OUTPUT_SHOWN")]
    pub(crate) shown: Option<String>,
}

#[derive(Deserialize)]
struct Matched {
    matcher: Option<String>,
    hooks: Vec<Run>,
    #[serde(flatten)]
    more: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
struct Run {
    #[serde(rename = "type")]
    kind: String,
    command: Option<String>,
    timeout: Option<u64>,
    #[serde(flatten)]
    more: BTreeMap<String, IgnoredAny>,
}

impl Standings {
    /// Each hook, in the file's order.
    pub(crate) fn all(self) -> Vec<Standing> {
        let mut all = Vec::new();
        for (event, groups) in self.hooks {
            for Matched {
                matcher,
                hooks,
                more,
            } in groups
            {
                all.extend(hooks.into_iter().map(|run| Standing {
                    event: event.clone(),
                    matcher: matcher.clone(),
                    command: run.command.filter(|_| run.kind == "command"),
                    timeout: run.timeout,
                    more: more.keys().chain(run.more.keys()).cloned().collect(),
                }));
            }
        }
        all
    }
}

/// `.claude/settings.json`, the keys co sets.
#[derive(Serialize)]
struct Settings {
    hooks: BTreeMap<Event, Vec<Group>>,
    /// Git's settings, which take the App's tokens, in a company with an App, and the window a session compacts itself in
    /// where `roles.toml` names one.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
}

/// The hooks of one event that share a matcher.
#[derive(Serialize)]
struct Group {
    #[serde(skip_serializing_if = "Option::is_none")]
    matcher: Option<&'static str>,
    hooks: [Hook; 1],
}

/// One command.
#[derive(Serialize)]
struct Hook {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    /// In seconds.
    timeout: u64,
}

/// `co hook settings`.
#[derive(Debug, Args)]
pub struct SettingsHook {}

impl SettingsHook {
    /// Prints the settings.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut hooks: BTreeMap<Event, Vec<Group>> = BTreeMap::new();
        let build = ctx.company.build();
        for line in Line::all(build)? {
            hooks.entry(line.event).or_default().push(Group {
                matcher: line.matcher,
                hooks: [Hook {
                    kind: "command",
                    command: line.command(&CHECKOUT),
                    timeout: line.timeout.as_secs(),
                }],
            });
        }
        let mut env = match AppConfig::named(build) {
            true => GitSettings::SESSION.env(),
            false => BTreeMap::new(),
        };
        if let Some(Compaction { window, .. }) = build.compaction(None)? {
            env.insert(Compaction::VARIABLE.to_owned(), window.to_string());
        }
        let settings = Settings { hooks, env };
        let text = serde_json::to_string_pretty(&settings)
            .map_err(|e| Refusal::new(format!("the settings: {e}")))?;
        ctx.out.print(text + "\n")?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co hook clones`.
#[derive(Debug, Args)]
pub struct ClonesHook {}

impl ClonesHook {
    /// Prints the file.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        ctx.out.print(PublicClones.to_string())?;
        Ok(ExitCode::SUCCESS)
    }
}
