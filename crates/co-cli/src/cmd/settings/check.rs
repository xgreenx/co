//! `co settings check`: all that is wrong in a checkout's settings and texts, as a list.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use co_command::{
    laid::{
        Installed,
        InstalledUnlike,
        Laid,
        Places,
        Unlike,
    },
    lock::{
        LockFolder,
        rules::ToolRules,
    },
};
use co_core::{
    Acts,
    Build,
    Compaction,
    Config,
    ConfigError,
    Env,
    GitDir,
    Home,
    IfThere as _,
    ORIGIN_UNTOLD,
    Refusal,
    Routing,
    SettingsStamp,
    company::{
        OWNER,
        Settings,
    },
    pattern,
};
use co_disk::DiskRules;
use co_github::{
    Mirror,
    Searched as _,
};
use co_ledger::Guide;
use co_memory::{
    Model,
    SearchFiles,
};
use co_reader::ReaderToml;
use co_roles::roles::Templates;
use co_run::{
    Lanes,
    RECORDER,
};
use co_slack::SlackSettings;
use co_store::hooks::HookFolder;
use co_usage::{
    Prices,
    prices::Unpriced,
};
use co_watch::unreleased::Unreleased;
use co_web::{
    WebPage,
    sample,
};
use regex::Regex;

use super::{
    SecretValue,
    Setting,
    checkout::{
        Checkout,
        Tables as _,
        Within as _,
    },
    commands::Texts,
    expected::{
        Expected,
        FILE,
    },
    staff::StaffRoll,
};
use crate::{
    Cli,
    cmd::{
        compiles::{
            FILE as COMPILES,
            Machine,
            Refused,
        },
        hook::{
            closed::SETTINGS,
            settings::{
                Printed,
                Standings,
            },
            shelltoml::{
                FILE as SHELL,
                ShellToml,
            },
        },
        update::{
            beside::Folder,
            web::{
                WEB,
                Web,
            },
        },
    },
};

/// The company's own table, and the ones beside the settings that a program of co reads.
const COMPANY: &str = "company.toml";
const TABLES: [&str; 4] = [COMPANY, "web.toml", FILE, COMPILES];
/// The folders of a checkout whose files the check reads, beside those that its settings name.
const FOLDERS: [&str; 3] = ["build", "docs", "personality"];
/// The most bytes of the documents that a role's text points at, together: each session reads them at its start.
const DOCUMENTS: usize = 19_000;
/// The most bytes of one rule.
const RULE: usize = 420;

/// A blank of a brief that nothing filled in; other words with a `$` are shell.
static UNFILLED: LazyLock<Regex> = pattern!(
    r"\$\{?(?:key|title|card|task|name|manager|reports|runs|pin|about|part|position|pr|lens)\b"
);
/// A document that a template names.
static DOCUMENT: LazyLock<Regex> = pattern!(r"`(docs/[\w.-]+\.md)`");
/// A step of the flow's table, and one of the short flow.
static STEP: LazyLock<Regex> = pattern!(r"(?m)^\| (\d+) \| \*\*([^*]+)\*\*");
static SHORT_STEP: LazyLock<Regex> = pattern!(r"(?m)^(\d+)\. \*\*([^*]+)\*\*");
/// The line of a file that a fault names, `:12:`: lines above it that come or go move it.
static LINE: LazyLock<Regex> = pattern!(r":\d+:");
/// The title of a decision, and of its rule.
static DECISION: LazyLock<Regex> = pattern!(r"(?m)^- \*\*(D-\d{3}) .*$");

/// What a check found.
#[derive(Debug, Default)]
pub struct Found {
    /// The checkout it looked at.
    root: PathBuf,
    wrong: Vec<String>,
    told: Vec<String>,
    /// The members its settings name that the staff lacks, each told too.
    strangers: Vec<String>,
    /// What is wrong in the skills of the home: none of the checkout's, so no fault of it.
    skills: Vec<String>,
}

/// A model whose price co does not know, in the row of the settings that names it.
struct NoPrice<'a> {
    row: String,
    model: &'a str,
}

impl fmt::Display for NoPrice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NoPrice { row, model } = self;
        write!(
            f,
            "{row} is {model}, a model whose price co does not know: write it into build/prices.toml as {}",
            Prices::name(model)
        )
    }
}

impl Found {
    /// What is wrong in the checkout `root` and in the skills and the lock of `home`; the page it names is fetched with `env`,
    /// and the members it names are those of `staff`.
    pub fn at(
        root: &Path,
        home: &Home,
        env: &Env,
        staff: &StaffRoll,
    ) -> Result<Found, Refusal> {
        let root = root
            .canonicalize()
            .map_err(|e| Refusal::new(format!("{}: {e}", root.display())))?;
        let build = Build::at(root.join("build"));
        let mut found = Found {
            root: root.clone(),
            ..Found::default()
        };
        let expected = match build.read::<Expected>(FILE) {
            Ok(expected) => Some(expected),
            Err(e) => {
                found.wrong.push(format!("build/{FILE}: {e}"));
                None
            }
        };
        found.tables(&build, expected.as_ref())?;
        found.unreleased(&build);
        found.members(&build, expected.as_ref(), staff);
        found.guards(&build);
        found.recorder(&build);
        found.programs(&build);
        found.started(&root, &build);
        found.judges(&build);
        found.recall(&build, home);
        found.company(&root, &build, env);
        found.texts(&root, &build);
        found.page(&root, env);
        found.lock(&build, home);
        found.compiles(&build, home);
        found.keeps(&build, home);
        found.program_folders(&build, home);
        found.commands(&root, expected.as_ref(), &home.claude_skills());
        match Checkout::of(&root, home, env) {
            Ok(checkout) => {
                found.briefs(&checkout);
                found.role_models(&build, &checkout);
                let unmet = expected
                    .map(|expected| expected.unmet(&checkout))
                    .unwrap_or_default();
                found.wrong.extend(unmet.iter().map(ToString::to_string));
            }
            Err(why) => found.wrong.push(why.to_string()),
        }
        Ok(found)
    }

    /// Tells each file that `routing.toml` names by its whole path and the newest main of its repository, as the daemon's
    /// `copies` hold it, does not have: renamed, split or gone, nobody is asked to review it. It is not wrong, since a file
    /// may come later than its reviewers. A repository without a copy is told as not
    /// looked at.
    pub fn paths(&mut self, copies: &Path) {
        // Settings that do not load are told as a fault.
        let Ok(config) = Config::load(&Build::at(self.root.join("build"))) else {
            return;
        };
        let (mut mains, mut told) = (BTreeMap::new(), BTreeSet::new());
        for rule in &config.routing.paths {
            let repo = &rule.repo;
            let main = mains
                .entry(repo)
                .or_insert_with(|| Mirror::newest_files(copies, &repo.parse().ok()?));
            told.extend(rule.globs.globs.iter().filter_map(|path| match main {
                _ if path.contains(['*', '?', '[', '{']) => None,
                Some(main) if main.contains(path) => None,
                Some(_) => Some(format!("build/routing.toml: {path} is no file on the main of {repo}, so nobody is asked to review it")),
                None => Some(format!("build/routing.toml: the paths of {repo} are not looked at: the daemon has no copy of it")),
            }));
        }
        self.told.extend(told);
    }

    /// Whether the check reads one of `paths` of the checkout whose settings are `build`.
    pub fn reads(build: &Build, paths: &[String]) -> bool {
        let texts = build.read::<Expected>(FILE).map(|expected| expected.texts);
        let texts = texts.unwrap_or_default();
        let places = FOLDERS
            .into_iter()
            .chain([SETTINGS])
            .chain(Laid::ALL.map(Laid::path));
        let places: Vec<&Path> = places
            .chain(texts.iter().map(String::as_str))
            .map(Path::new)
            .collect();
        paths.iter().any(|path| {
            places
                .iter()
                .any(|place| Path::new(path).starts_with(place))
        })
    }

    /// Each thing that is wrong.
    pub fn wrong(&self) -> &[String] {
        &self.wrong
    }

    /// The members its settings name that the staff lacks, as lines that stop no merge; empty where there are none.
    pub fn strangers(&self) -> String {
        match self.strangers.is_empty() {
            true => String::new(),
            false => format!(
                "\nIt names members the staff lacks, which stop no merge: a limit on one of them holds for nobody.{}",
                self.listed(&self.strangers)
            ),
        }
    }

    /// What is wrong here that `before` doesn't have, whatever line of a file and whatever checkout each names.
    pub fn beyond(&self, before: &Found) -> Vec<&str> {
        let had: BTreeSet<String> = before
            .wrong
            .iter()
            .map(|fault| before.said(fault))
            .collect();
        let new = self
            .wrong
            .iter()
            .filter(|fault| !had.contains(&self.said(fault)));
        new.map(String::as_str).collect()
    }

    /// `faults` found here, a line each, a file of the checkout by its path in it: one laid for a look has another folder at
    /// the next.
    pub fn listed(&self, faults: impl IntoIterator<Item = impl AsRef<str>>) -> String {
        let folder = format!("{}/", self.root.display());
        let faults = faults.into_iter();
        faults
            .map(|fault| format!("\n- {}", fault.as_ref().replace(&folder, "")))
            .collect()
    }

    /// `fault` without the checkout's folder and the line of a file it names.
    fn said(&self, fault: &str) -> String {
        let fault = fault.replace(&self.root.display().to_string(), "");
        LINE.replace_all(&fault, ":").into_owned()
    }

    /// Notes what `checked` says is wrong with `what`.
    fn hold<T>(
        &mut self,
        what: &str,
        checked: Result<T, impl fmt::Display>,
    ) -> Option<T> {
        checked
            .map_err(|e| self.wrong.push(format!("{what}: {e}")))
            .ok()
    }

    /// Each table reads, and none is there that nobody reads.
    fn tables(
        &mut self,
        build: &Build,
        expected: Option<&Expected>,
    ) -> Result<(), Refusal> {
        for setting in Setting::ALL {
            self.hold(&format!("build/{setting}"), setting.read(build));
        }
        self.hold("build/roles.toml", build.seats());
        let mut read: BTreeSet<&str> = Setting::ALL
            .map(Setting::file)
            .into_iter()
            .chain(TABLES)
            .collect();
        for (table, reader) in expected.iter().flat_map(|expected| &expected.read_by) {
            match build.checkout().read_within(reader) {
                Ok(text) if text.contains(table.as_str()) => {}
                Ok(_) => self.wrong.push(format!(
                    "build/{FILE}: read-by: {reader} does not name {table}"
                )),
                Err(e) => self
                    .wrong
                    .push(format!("build/{FILE}: read-by: {reader}: {e}")),
            }
            read.insert(table);
        }
        let folder = build.path();
        let tables = folder
            .tables()
            .map_err(|e| Refusal::new(format!("{}: {e}", folder.display())))?;
        let nobody = tables.iter().filter(|table| !read.contains(table.as_str()));
        let nobody = nobody.map(|table| {
            format!("build/{table}: nobody reads it; `read-by` in build/{FILE} names a reader that is no part of co")
        });
        self.wrong.extend(nobody);
        Ok(())
    }

    /// Each switch that is off has its entry in `unreleased.toml`, and each entry a switch that is off, where the company has
    /// that file.
    fn unreleased(&mut self, build: &Build) {
        let file = format!("build/{}", Unreleased::FILE);
        // A file that does not read is told among the tables.
        let Ok(Some(unreleased)) = Unreleased::of(build) else {
            return;
        };
        let (switched, _) = Setting::switched(build);
        let faults = unreleased.faults(&switched).into_iter();
        self.wrong
            .extend(faults.map(|fault| format!("{file}: {fault}")));
    }

    /// Tells each member that `limits.toml` or a `[[limits]]` line names and `staff` lacks, and each in `limits.toml`
    /// who left; a line may name one who left for a case of the past. None of it is wrong, but a word of the lock or of a list
    /// in `routing.toml` that is no role either: one spelled wrong locks a member who stands outside, frees one that the lock
    /// holds, or leaves out one whom the list is for.
    fn members(&mut self, build: &Build, expected: Option<&Expected>, staff: &StaffRoll) {
        let StaffRoll::Known { now, left } = staff else {
            self.told.push(format!(
                "the members of build/limits.toml, build/{SHELL} and build/{FILE} are not asked: no company's staff is here"
            ));
            return;
        };
        let limits = build
            .limits()
            .map(|limits| limits.limits)
            .unwrap_or_default();
        let gone = limits
            .iter()
            .map(|limit| limit.member.as_str())
            .filter(|name| !now.contains(*name) && left.contains(*name));
        self.told.extend(
            gone.map(|name| format!("build/limits.toml: {name} has left the staff")),
        );
        self.strangers = staff.strangers(build, expected).unwrap_or_default();
        self.told.extend(self.strangers.iter().cloned());
        // A table that does not read is told where the tables are.
        let Ok(roles) = build.roles() else {
            return;
        };
        let (shell, routing) = (ShellToml::of(build), Routing::load(build));
        let locked = shell.iter().flat_map(|shell| &shell.lock);
        let locked = locked.flat_map(|lock| lock.who.listed());
        let locked = locked.map(|name| (format!("build/{SHELL}: [lock]"), name));
        let served = routing.iter().flat_map(|routing| {
            [
                ("next_piece", &routing.next_piece),
                ("news", &routing.news),
                ("fresh_start", &routing.fresh_start),
            ]
        });
        let served = served.flat_map(|(key, whom)| {
            let place = format!("build/{}: {key}", Setting::Routing);
            let names = whom.listed().iter();
            names.map(move |name| (place.clone(), name))
        });
        let unknown = locked
            .chain(served)
            .filter(|(_, name)| !roles.has(name) && !now.contains(*name));
        for (place, name) in unknown {
            match left.contains(name) {
                true => self
                    .told
                    .push(format!("{place} names {name}, who has left the staff")),
                false => self.wrong.push(format!(
                    "{place} names {name}, neither a role nor a member of the staff"
                )),
            }
        }
    }

    /// The folders in which the company's own programs find others are ones that nobody else writes.
    fn programs(&mut self, build: &Build) {
        // A file that does not read is told where the files are.
        let Ok(acts) = Acts::of(&build.path().join("acts"), build) else {
            return;
        };
        let what = format!("build/{}: `path` of `[program]`", Setting::Acts);
        for folder in acts.program().path.iter().flatten() {
            if let Some(None) = self.hold(&what, folder.ready()) {
                self.told.push(format!(
                    "{what}: {} is not there, so it is passed over",
                    folder.as_ref().display()
                ));
            }
        }
    }

    /// Each program of `[start]` can be started: no command of co has its name, and its row holds nothing that is never
    /// read. Each guard of `[guard]` is met by one of them or of those that co ships. A program without a stand-in is told
    /// where the company has stand-ins.
    fn started(&mut self, root: &Path, build: &Build) {
        // A file that does not read is told where the files are.
        let Ok(lanes) = Lanes::of(build) else {
            return;
        };
        self.wrong.extend(lanes.idle_guards().map(|name| {
            format!(
                "build/{}: `[guard.{name}]` guards nothing: no program that co starts has this file name in small letters",
                Setting::Lanes
            )
        }));
        let what = format!("build/{}: `[start.", Setting::Lanes);
        let builds = root.join("bin/builds");
        for (name, row) in lanes.own_programs() {
            let name = name.to_string();
            if Cli::has(&name) {
                self.wrong.push(format!(
                    "{what}{name}]` is never read: `co {name}` is a command of co"
                ));
            }
            if row.is_here_unread() {
                self.wrong.push(format!(
                    "{what}{name}]`: `here` is never read, since co starts its own copy of that program"
                ));
            }
            let stand_in = builds.join(&name);
            if builds.is_dir() && !stand_in.exists() {
                self.told.push(format!(
                    "{what}{name}]` has no stand-in, so {name} typed alone starts past co: link {} to that of cargo",
                    stand_in.display()
                ));
            }
        }
    }

    /// The models whose sessions the company's settings pay for have a price: without one, nothing ends a session that
    /// costs too much.
    fn judges(&mut self, build: &Build) {
        // A file that does not read is told where the files are.
        let Ok(prices) = Prices::of(build) else {
            return;
        };
        let reader = build.read_if_there::<ReaderToml>(Setting::Reader.file());
        let slack = build.read_if_there::<SlackSettings>(Setting::Slack.file());
        let models = [
            (
                Setting::Reader,
                reader.ok().flatten().map(|file| file.model),
            ),
            (
                Setting::Slack,
                slack.ok().flatten().map(|file| file.answers.model),
            ),
        ];
        for (file, model) in models {
            if let Some(model) = model.filter(|model| !prices.lists(model)) {
                self.wrong.push(format!(
                    "build/{file}: {}",
                    Unpriced(Prices::name(&model).to_owned())
                ));
            }
        }
    }

    /// Tells each role whose model has no price: what its members spend counts for nothing until it has one.
    fn role_models(&mut self, build: &Build, checkout: &Checkout) {
        // A table that does not read is told where the tables are.
        let prices = Prices::of(build).unwrap_or_default();
        let roles = checkout.catalog.roles.values();
        let unknown = roles
            .filter_map(|role| Some((role, role.model_id()?)))
            .filter(|(_, model)| !prices.lists(model));
        self.told.extend(unknown.map(|(role, model)| {
            let row = format!(
                "build/{}: the `model` of `[role.{}]`",
                Build::ROLES,
                role.key
            );
            NoPrice { row, model }.to_string()
        }));
    }

    /// The model that `co recall` searches by is one it can run, where its files are there.
    fn recall(&mut self, build: &Build, home: &Home) {
        // A file that does not read is told where the files are.
        let Ok(model) = Model::of(build) else {
            return;
        };
        let files = SearchFiles::of(model, home, home.path());
        if files.stands() {
            self.hold("build/memory.toml", files.check());
        }
    }

    /// Each role and repository that `[leaves]` of `lanes.toml` guards is one it can guard: one spelled wrong lets the changes
    /// go that it was to keep.
    fn guards(&mut self, build: &Build) {
        // A table that does not read is told where the tables are.
        let (Ok(lanes), Ok(roles)) = (Lanes::of(build), build.roles()) else {
            return;
        };
        let idle = lanes.leaving().map(|leaves| leaves.idle_guards(&roles));
        let idle = idle.into_iter().flatten();
        self.wrong
            .extend(idle.map(|name| format!("build/lanes.toml: `guarded` names {name}")));
    }

    /// The queue and the other machine start the program that `[record]` of `lanes.toml` needs.
    fn recorder(&mut self, build: &Build) {
        // A table that does not read is told where the tables are.
        let Ok(lanes) = Lanes::of(build) else {
            return;
        };
        let lacking = lanes.without_recorder().into_iter();
        self.wrong.extend(lacking.map(|list| {
            format!("build/lanes.toml: `[record]` needs `{RECORDER}`, which {list} lacks")
        }));
    }

    /// The hooks of the sessions and the files co lays are what co prints for the company of the checkout.
    fn company(&mut self, root: &Path, build: &Build, env: &Env) {
        let (what, file) = (format!("build/{COMPANY}"), build.path().join(COMPANY));
        let text = self.hold(&what, fs::read_to_string(&file));
        let Some(company) =
            text.and_then(|text| self.hold(&what, Settings::read(&file, &text)))
        else {
            return;
        };
        // A table that does not read is told where the tables are.
        let prices = Prices::of(build).unwrap_or_default();
        let unknown = company
            .models()
            .into_iter()
            .filter(|(_, model)| !prices.lists(model));
        // A new model may serve before its price is known: it is told, and holds no settings back.
        self.told.extend(unknown.map(|(key, model)| {
            let row = format!("{what}: `{key}` of `models` under `[claude]`");
            NoPrice { row, model }.to_string()
        }));
        // Settings that do not load are told where the lines are asked.
        if let Ok(config) = Config::load(build) {
            self.hold(
                &what,
                SecretValue::none_in(&company.claude_env, &config.approvals),
            );
        }
        let folders = ShellToml::folders(build);
        if let Some(places) = self.hold(&what, Places::of(&company, folders.below_home()))
        {
            self.laid(root, &places, env);
        }
        // The clone can know an old name, so this holds no settings back.
        let clone = GitDir::of(root).filter(|_| company.remote);
        let main = clone.as_ref().map(GitDir::origin_main);
        if let Some(None) = main {
            self.told.push(format!(
                "{what}: co takes {} for the company's main branch, and {ORIGIN_UNTOLD}",
                company.main
            ));
        }
        if let Some(main) = main.flatten().filter(|main| main.name != company.main) {
            self.told.push(format!(
                "{what}: co takes {} for the company's main branch, and origin's default branch is {1}: write \
                 `main = \"{1}\"` under `[company]`, or run `git remote set-head origin -a` if it was renamed since",
                company.main, main.name
            ));
        }
        let text = self.hold(SETTINGS, fs::read_to_string(root.join(SETTINGS)));
        if let Some(text) = &text {
            self.stamp(text);
        }
        if company.owner_login.is_none() {
            self.told.push(format!(
                "{what}: no `login` under `[owner]`, so no comment, review or merge on GitHub counts as {OWNER}'s"
            ));
        }
        let hooks = text.and_then(|text| {
            self.hold(SETTINGS, serde_json::from_str::<Standings>(&text))
        });
        let Some(hooks) = hooks else { return };
        if hooks.off {
            self.wrong
                .push(format!("{SETTINGS}: `disableAllHooks` turns each hook off"));
        }
        self.compactions(build, &hooks);
        let printed = Printed::of(build, &company.checkout);
        let Some(printed) = self.hold("build/roles.toml", printed) else {
            return;
        };
        let stand = hooks.all();
        let missing = printed
            .iter()
            .filter(|own| !stand.iter().any(|hook| own.is(hook)));
        self.wrong.extend(missing.map(|own| {
            format!(
                "{SETTINGS}: no hook as `co hook settings` prints it: {}",
                own.hook
            )
        }));
        let own = stand
            .iter()
            .filter(|hook| !printed.iter().any(|own| own.is(hook)));
        self.told.extend(
            own.map(|hook| format!("{SETTINGS}: a hook that co does not print: {hook}")),
        );
    }

    /// The stamp in the settings `text` is the one that fits it: by it a session with older settings is known.
    fn stamp(&mut self, text: &str) {
        let (name, fits) = (SettingsStamp::VARIABLE, SettingsStamp::of(text));
        match SettingsStamp::in_text(text) {
            None => self.told.push(format!(
                "{SETTINGS}: `env` has no `{name}`, so nobody sees which session runs with older settings"
            )),
            Some(stamp) if stamp != fits => self.wrong.push(format!(
                "{SETTINGS}: `{name}` is \"{stamp}\" and has to be \"{fits}\": `co settings stamp`, run in this checkout, writes it"
            )),
            Some(_) => {}
        }
    }

    /// Every session starts with the window that `build` names; the sizes at which conversations are compacted are told.
    fn compactions(&mut self, build: &Build, standings: &Standings) {
        // Roles that do not load are told where the lines are asked.
        let (Ok(Some(all)), Ok(own)) = (build.compaction(None), build.own_compactions())
        else {
            return;
        };
        let (name, window) = (Compaction::VARIABLE, all.window);
        if standings.env.window.as_deref() != Some(window.to_string().as_str()) {
            self.wrong.push(format!(
                "{SETTINGS}: `env` lacks `{name}` = \"{window}\", the `compact_at` of build/roles.toml"
            ));
        }
        let own: String = own
            .into_iter()
            .map(|(role, at)| format!(", those of role {role} at {at}"))
            .collect();
        self.told.push(format!(
            "build/roles.toml: conversations are compacted at {window} tokens{own}"
        ));
    }

    /// The fault of `laid`, a file that co lays, where another text stands there.
    pub(crate) fn differs(laid: &str) -> String {
        format!("{laid}: {}; `co settings lay` lays it", Unlike::Differs)
    }

    /// The files co lays stand as it lays them in the checkout `root`, but for one whose setting is missing, which is
    /// told; and the hooks git runs in its repository are co's. An older text of co's in a hook is told: the program
    /// that serves laid it, and `co update` lays the new one.
    fn laid(&mut self, root: &Path, places: &Places, env: &Env) {
        for laid in Laid::ALL {
            // What co can't write without a setting is told, so a company without it keeps working.
            if let Some(wanting) = laid.wants(places) {
                self.told.push(format!("{laid}: {wanting}"));
                continue;
            }
            match laid.unlike(root, places) {
                Ok(None) => {}
                Ok(Some(Unlike::Differs)) => self.wrong.push(Found::differs(laid.path())),
                Ok(Some(unlike)) => self
                    .wrong
                    .push(format!("{laid}: {unlike}; `co settings lay` lays it")),
                Err(e) => self.wrong.push(format!("{laid}: {e}")),
            }
        }
        let hooks = match HookFolder::at(root, env) {
            Ok(hooks) => hooks,
            Err(e) => {
                self.told.push(format!("git's hooks are not checked: {e}"));
                return;
            }
        };
        let needed = match Installed::of(root) {
            Ok(needed) => needed,
            Err(e) => {
                self.wrong.push(format!("git's hooks: {e}"));
                return;
            }
        };
        for hook in needed {
            let path = hooks.path(hook.name());
            match hook.unlike(&hooks, places) {
                Ok(None) => {}
                Ok(Some(InstalledUnlike::Laid(Unlike::Differs))) => {
                    self.told.push(format!(
                        "{}: an older text of co's; `co update` lays the new one",
                        path.display()
                    ))
                }
                Ok(Some(unlike)) => self.wrong.push(format!(
                    "{}: {unlike}; `co settings lay --hooks` lays co's",
                    path.display()
                )),
                Err(e) => self.wrong.push(format!("{}: {e}", path.display())),
            }
        }
    }

    /// Each folder that a build gets is one that it may have; one that is not installed is told.
    fn compiles(&mut self, build: &Build, home: &Home) {
        let what = format!("build/{COMPILES}");
        let Some(table) = self.hold(&what, Machine::of(build)) else {
            return;
        };
        let given = match table.given(build, home) {
            // Under the lock nobody looks into its places; the daemon, which gives the folders, does.
            Err(ConfigError::Read { source, .. })
                if source.kind() == io::ErrorKind::PermissionDenied =>
            {
                self.told
                    .push(format!("the folders of {what} are not checked: {source}"));
                return;
            }
            given => given,
        };
        let Some(given) = self.hold(&what, given) else {
            return;
        };
        for refused in given.refused {
            let said = format!("{what}: {refused}");
            match refused {
                // What a machine has installed is no state of the checkout.
                Refused::Gone(_) | Refused::NoFolder(_) | Refused::Io(..) => {
                    self.told.push(said);
                }
                _ => self.wrong.push(said),
            }
        }
    }

    /// What the disk's settings keep is there. What is not is told: another machine may hold it.
    fn keeps(&mut self, build: &Build, home: &Home) {
        // Whether the table reads is told with the others.
        let Ok(rules) = DiskRules::of(build) else {
            return;
        };
        if let Some(told) = rules.told_of_keep(home.path()) {
            self.told.push(format!("build/{}: {told}", DiskRules::FILE));
        }
    }

    /// Each folder where the settings look for programs is kept by their lock, where they have one, and is there. One that is
    /// not there is told: another machine may hold it.
    fn program_folders(&mut self, build: &Build, home: &Home) {
        // Whether the table reads is told with the others; no line names the usual folders.
        let Ok(ShellToml {
            program_folders: Some(folders),
            lock,
            ..
        }) = ShellToml::of(build)
        else {
            return;
        };
        if let Some(lock) = lock {
            let open = folders
                .within(home.path())
                .filter(|folder| !lock.keeps(folder, home.path()));
            self.wrong.extend(open.map(|folder| {
                format!(
                    "build/{SHELL}: `program_folders` names {}, which `kept` of `[lock]` does not hold",
                    folder.display()
                )
            }));
        }
        let gone = folders
            .within(home.path())
            .filter(|folder| !folder.is_dir());
        self.told.extend(gone.map(|folder| {
            format!(
                "build/{SHELL}: `program_folders` names {}, and no folder is there: no program is found in it",
                folder.display()
            )
        }));
    }

    /// The lock of macOS stands in `home` as `[lock]` of the checkout's `shell.toml` has it. What differs is told: a
    /// change of the table is laid after it merged. What reads all the same in a closed place is no state of the checkout:
    /// `co lock check` looks for it. A table that does not read is told with the others. The table and the rules
    /// of Claude Code name the same paths: a difference is wrong.
    fn lock(&mut self, build: &Build, home: &Home) {
        let Ok(Some(lock)) = ShellToml::of(build).map(|shell| shell.lock) else {
            return;
        };
        // Whether that file is there and is JSON is told with the hooks.
        let rules = fs::read_to_string(self.root.join(SETTINGS)).ok();
        match rules.map(|text| serde_json::from_str::<ToolRules>(&text)) {
            Some(Ok(rules)) => {
                let unruled = rules.unruled(&lock, home);
                self.wrong
                    .extend(unruled.iter().map(|path| format!("{SETTINGS}: {path}")));
            }
            Some(Err(e)) if e.is_data() => self.wrong.push(format!("{SETTINGS}: {e}")),
            Some(Err(_)) | None => {}
        }
        let compared = LockFolder::of(home).and_then(|parts| {
            let gone = parts.gone(&lock)?;
            let (lock, said) = lock.standing(parts.home())?;
            Ok((parts.unlike(&lock)?, said, parts.idle(&lock)?, gone))
        });
        match compared {
            Ok((unlike, said, idle, gone)) => {
                self.wrong
                    .extend(gone.iter().map(|gone| format!("the lock: {gone}")));
                self.told.extend(idle.map(|idle| idle.to_string()));
                self.told.extend(unlike.iter().map(|part| {
                    format!(
                        "{}: it is not as co lays it; `co settings lay --lock` does",
                        part.display()
                    )
                }));
                self.told
                    .extend(said.iter().map(|remark| format!("the lock: {remark}")));
            }
            Err(e) => self.told.push(format!("the lock is not checked: {e}")),
        }
    }

    /// Each `co` command and option that the texts `expected` names, and the skills below `skills`, name is one of this
    /// program's.
    fn commands(&mut self, root: &Path, expected: Option<&Expected>, skills: &Path) {
        let cli = Cli::of_company(&Build::at(root.join("build")));
        let places = expected.map_or(&[][..], |expected| expected.texts.as_slice());
        if expected.is_some() && places.is_empty() {
            self.told.push(format!(
                "build/{FILE}: `texts` names none, so no text's commands are asked"
            ));
        }
        let missing = Texts::missing(root, places);
        self.wrong.extend(
            missing.iter().map(|place| {
                format!("build/{FILE}: texts: {place} is not in the checkout")
            }),
        );
        let unknown = Texts::of(root, places).unknown(&cli);
        self.wrong.extend(unknown.iter().map(ToString::to_string));
        let unknown = Texts::skills(skills).unknown(&cli);
        self.skills.extend(unknown.iter().map(ToString::to_string));
    }

    /// What `co recall` searches is there, and the short texts hold the long ones' steps and decisions and stay short.
    fn texts(&mut self, root: &Path, build: &Build) {
        let missing = self
            .hold("build/recall.toml", Guide::missing(build))
            .unwrap_or_default();
        self.wrong.extend(
            missing
                .iter()
                .map(|place| format!("build/recall.toml: {place} holds no text")),
        );

        let mut documents = BTreeSet::new();
        for template in ["agent.md", "contractor.md"] {
            let text = fs::read_to_string(build.path().join("templates").join(template))
                .unwrap_or_default();
            documents.extend(
                DOCUMENT
                    .captures_iter(&text)
                    .map(|found| found[1].to_owned()),
            );
        }
        let mut size = 0;
        for document in documents {
            size += self
                .hold(&document, fs::read(root.join(&document)))
                .map_or(0, |text| text.len());
        }
        if size >= DOCUMENTS {
            let why = format!(
                "the documents it points at have {size} bytes together, and {DOCUMENTS} are too many"
            );
            self.wrong.push(format!("build/templates/agent.md: {why}"));
        }
        self.same(
            root,
            ["docs/flow.md", "docs/flow-steps.md"],
            [&STEP, &SHORT_STEP],
        );
        self.same(
            root,
            ["docs/decisions.md", "docs/rules.md"],
            [&DECISION, &DECISION],
        );
        let rules = fs::read_to_string(root.join("docs/rules.md")).unwrap_or_default();
        let long = DECISION
            .captures_iter(&rules)
            .filter(|rule| rule[0].len() >= RULE);
        self.wrong.extend(
            long.map(|rule| {
                format!("docs/rules.md: {} has {RULE} bytes or more", &rule[1])
            }),
        );
    }

    /// The `short` text has what the `long` one has, in its order. A company with neither has nothing to hold.
    fn same(
        &mut self,
        root: &Path,
        [long, short]: [&str; 2],
        [in_long, in_short]: [&Regex; 2],
    ) {
        if !root.join(long).is_file() && !root.join(short).is_file() {
            return;
        }
        let mut each = |file: &str, pattern: &Regex| -> Vec<String> {
            let text = self
                .hold(file, fs::read_to_string(root.join(file)))
                .unwrap_or_default();
            let found = pattern.captures_iter(&text);
            found
                .map(|found| {
                    found
                        .iter()
                        .skip(1)
                        .flatten()
                        .map(|part| part.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        };
        let (all, listed) = (each(long, in_long), each(short, in_short));
        if all.is_empty() {
            self.wrong
                .push(format!("{long}: nothing in it reads as {short} lists it"));
        } else if all != listed {
            let odd = all
                .iter()
                .filter(|one| !listed.contains(one))
                .chain(listed.iter().filter(|one| !all.contains(one)));
            let odd: Vec<&str> = odd.map(String::as_str).collect();
            let what = if odd.is_empty() {
                "the order, or one twice".to_owned()
            } else {
                odd.join(", ")
            };
            self.wrong
                .push(format!("{short}: it differs from {long} in {what}"));
        }
    }

    /// Each brief is whole.
    fn briefs(&mut self, checkout: &Checkout) {
        self.wrong.extend(Templates::of(&checkout.build).check());
        let catalog = &checkout.catalog;
        for role in catalog.roles.values() {
            let mut briefs = Vec::new();
            if role.brief.is_empty() {
                briefs.push((format!("the brief of {}", role.key), checkout.brief(role)));
            }
            if catalog.reviewer(&role.key).is_ok() {
                briefs.push((
                    format!("the review brief of {}", role.key),
                    checkout.review(role),
                ));
            }
            for (name, brief) in briefs {
                let Some(text) = self.hold(&name, brief) else {
                    continue
                };
                let blanks: BTreeSet<&str> = UNFILLED
                    .find_iter(&text)
                    .map(|blank| blank.as_str())
                    .collect();
                self.wrong.extend(
                    blanks
                        .iter()
                        .map(|blank| format!("{name}: nothing fills {blank}")),
                );
            }
        }
    }

    /// The page that the company names answers this program.
    fn page(&mut self, root: &Path, env: &Env) {
        let text = match fs::read_to_string(root.join(WEB)).if_there() {
            Ok(None) => return,
            read => self.hold(WEB, read).flatten(),
        };
        let Some(web) = text.and_then(|text| self.hold(WEB, text.parse::<Web>())) else {
            return;
        };
        let compared = Found::compared(web, env);
        if self.hold(WEB, compared) == Some(0) {
            self.wrong.push(format!(
                "{WEB}: the page keeps no copy of the samples, so no answer was compared"
            ));
        }
    }

    /// How many answers of the page's samples this program gives.
    fn compared(web: Web, env: &Env) -> Result<usize, String> {
        let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
        let (fetched, page) =
            (folder.path().join("page.git"), folder.path().join("page"));
        fs::create_dir(&fetched).map_err(|e| e.to_string())?;
        let files = Folder::of_page(&web.into(), &fetched, env)?;
        files.stage(&page).map_err(|e| e.to_string())?;
        WebPage::read(&page).map_err(|e| e.to_string())?;
        sample::compared(&page).map_err(|e| e.to_string())
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A reader's error may have several lines.
        let below = |line: &String| line.trim_end().replace('\n', "\n  ");
        writeln!(f, "Read in {}.", self.root.display())?;
        self.wrong
            .iter()
            .try_for_each(|line| writeln!(f, "- {}", below(line)))?;
        self.told
            .iter()
            .try_for_each(|line| writeln!(f, "Nothing wrong: {}", below(line)))?;
        self.skills
            .iter()
            .try_for_each(|line| writeln!(f, "In a skill: {}", below(line)))
    }
}
