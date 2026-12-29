//! One checkout's settings and texts, each read once, and the blanks that a line of `build/expected.toml` may hold.

use std::{
    collections::BTreeSet,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_command::names::Names;
use co_core::{
    Build,
    Config,
    Env,
    Home,
    Realpath as _,
    Refusal,
    StaffLimits,
    company::{
        CHECKOUT,
        OWNER,
        WORK,
    },
};
use co_roles::roles::{
    Catalog,
    Compose,
    Member,
    Part,
    Reviewer,
    Role,
    Templates,
};

use super::expected::FILE;
use crate::cmd::hook::{
    closed::Closed,
    triggers::Table,
};

/// The task pin a brief names here; a line writes `{pin}`.
const PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The personality commit a review brief names; `{personality}`.
const PERSONALITY: &str = "ffffffffffffffffffffffffffffffffffffffff";
/// The pull request a review brief is for; `{pr}`.
const PR: &str = "https://github.com/ada/company/pull/5";
/// The home a closed line is read in; `{home}`.
pub(crate) const HOME: &str = "/Users/someone";
/// The letters and digits that `{36}` stands for, repeated.
const LETTERS: &str = "a1B2c3D4e5F6";

/// A folder whose files a line may name.
pub(crate) trait Within {
    /// The text of `file` below this folder; a path or a link that leads out of it is refused, there or not.
    fn read_within(&self, file: &str) -> io::Result<String>;
}

impl Within for Path {
    fn read_within(&self, file: &str) -> io::Result<String> {
        let outside = || io::Error::other("it lies outside the checkout");
        let path = self.join(file).realpath();
        if !path.starts_with(self.realpath()) {
            return Err(outside());
        }
        // `realpath` leaves a link past its last hop as written: what the system resolves is what is read.
        let resolved = path.canonicalize()?;
        if !resolved.starts_with(self.canonicalize()?) {
            return Err(outside());
        }
        fs::read_to_string(resolved)
    }
}

/// A folder that holds settings.
pub(crate) trait Tables {
    /// The names of its `.toml` files, in their order.
    fn tables(&self) -> io::Result<BTreeSet<String>>;
}

impl Tables for Path {
    fn tables(&self) -> io::Result<BTreeSet<String>> {
        let mut tables = BTreeSet::new();
        for entry in fs::read_dir(self)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name.ends_with(".toml") {
                tables.insert(name);
            }
        }
        Ok(tables)
    }
}

/// What the lines are asked of: one checkout's settings and texts, each read once.
pub(crate) struct Checkout {
    pub(crate) root: PathBuf,
    pub(crate) build: Build,
    pub(crate) catalog: Catalog,
    pub(crate) config: Config,
    pub(crate) limits: StaffLimits,
    pub(crate) closed: Closed,
    pub(crate) table: Table,
    pub(crate) names: Names,
}

impl Checkout {
    /// The settings of the checkout `root`, whose search for names knows the skills of `home` and runs git with `env`.
    pub(crate) fn of(root: &Path, home: &Home, env: &Env) -> Result<Checkout, Refusal> {
        let build = Build::at(root.join("build"));
        let refused = |what: &str, why: &dyn fmt::Display| {
            Refusal::new(format!("build/{FILE} is not asked: {what}: {why}"))
        };
        Ok(Checkout {
            catalog: Catalog::load(&build).map_err(|e| refused("the roles", &e))?,
            config: Config::load(&build).map_err(|e| refused("the settings", &e))?,
            limits: build.limits().map_err(|e| refused("limits.toml", &e))?,
            table: Table::of(&build).map_err(|e| refused("triggers.toml", &e))?,
            names: Names::of(&build, home, env.clone())
                .map_err(|e| refused("the names", &e))?,
            closed: Closed::of(root, Path::new(HOME))?,
            root: root.to_owned(),
            build,
        })
    }

    /// The text of its file `file`, or why it does not read.
    pub(crate) fn file(&self, file: &str) -> Result<String, String> {
        self.root
            .read_within(file)
            .map_err(|e| format!("{file}: {e}"))
    }

    /// `text` with each blank filled, `role` for `{role}`. A brace around anything but small letters, digits and `:/-` is
    /// no blank; a blank that nothing fills is refused.
    pub(crate) fn filled(&self, text: &str, role: &str) -> Result<String, String> {
        let mut said = String::new();
        let mut rest = text;
        while let Some((before, from)) = rest.split_once('{') {
            said.push_str(before);
            let in_blank = |c: char| {
                c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || matches!(c, ':' | '/' | '-')
            };
            match from.split_once('}') {
                Some((blank, behind))
                    if !blank.is_empty() && blank.chars().all(in_blank) =>
                {
                    said.push_str(&self.blank(blank, role)?);
                    rest = behind;
                }
                _ => {
                    said.push('{');
                    rest = from;
                }
            }
        }
        Ok(said + rest)
    }

    /// What `blank` stands for.
    fn blank(&self, blank: &str, role: &str) -> Result<String, String> {
        match blank.split_once(':') {
            Some(("part", path)) => return self.part(path),
            Some(("hex", length)) => return some("0a1b2c3d", length),
            _ => {}
        }
        if blank.chars().all(|c| c.is_ascii_digit()) {
            return some(LETTERS, blank);
        }
        Ok(match blank {
            "pin" => PIN.to_owned(),
            "personality" => PERSONALITY.to_owned(),
            "pr" => PR.to_owned(),
            "home" => HOME.to_owned(),
            "role" => role.to_owned(),
            "checkout" => CHECKOUT.to_string(),
            "work" => WORK.to_string(),
            "owner" => OWNER.to_string(),
            _ => return Err(format!("nothing fills the blank {{{blank}}}")),
        })
    }

    /// The shared part of a brief at `path`, without its ending.
    fn part(&self, path: &str) -> Result<String, String> {
        let part = Part::ALL
            .into_iter()
            .find(|part| part.path.trim_end_matches(".md") == path);
        let part = part.ok_or_else(|| format!("no part of a brief is at {path}"))?;
        Templates::under(&self.root)
            .part(part, &[])
            .map_err(|e| e.to_string())
    }

    /// The brief of `role` for a member of a task.
    pub(crate) fn brief(&self, role: &Role) -> Result<String, String> {
        let member = Member {
            task: "T-0001",
            name: "dev-api",
            manager: "local_abc",
            reports: "lead-9",
            runs: 10,
            about: None,
            pin: PIN,
        };
        self.compose()
            .brief(role, &member)
            .map_err(|e| e.to_string())
    }

    /// Its brief for a review.
    pub(crate) fn review(&self, role: &Role) -> Result<String, String> {
        let reviewer = Reviewer {
            pr: PR,
            name: "review-5",
            manager: "local_abc",
            runs: 3,
            pin: PIN,
            personality: PERSONALITY,
        };
        self.compose()
            .review(role, &reviewer)
            .map_err(|e| e.to_string())
    }

    fn compose(&self) -> Compose<'_> {
        Compose {
            root: &self.root,
            catalog: &self.catalog,
        }
    }
}

/// `length` characters of `of`, repeated.
fn some(of: &str, length: &str) -> Result<String, String> {
    match length.parse() {
        Ok(length) if length <= 200 => Ok(of.chars().cycle().take(length).collect()),
        _ => Err(format!("{length:?} is no length up to 200")),
    }
}
