//! A version's first full eight minutes against each eight minutes of the versions before.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    PullRequestRef,
    TEAM_LEAD,
};
use co_github::{
    Arrived,
    GitHubError,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};

use super::{
    Cost,
    CostsError,
    Stretch,
};
use crate::{
    duty::{
        Tell,
        To,
    },
    program::Program,
};

/// A request that came with a version, and files it changed.
pub(crate) struct Brought {
    /// The request.
    pub(crate) pr: PullRequestRef,
    /// The files, from the repository's root.
    pub(crate) files: Vec<String>,
}

/// How many times as much is clearly more.
const TIMES: f64 = 1.5;
/// How often a command has to have run in a stretch for its middle time to say something.
const RUNS: usize = 20;
/// What is measured, each with how much more of it in eight minutes is worth a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measure {
    /// Processor time, its programs' too, in microseconds: worth a word from 36 s, a thirteenth of a core.
    Core,
    /// Bytes read from a disk: worth a word from 200 MB.
    Read,
    /// Programs started: worth a word from 200.
    Programs,
    /// A command's middle time, in milliseconds: worth a word from 100.
    Middle,
}

impl Measure {
    const OF_A_PART: [Measure; 3] = [Measure::Core, Measure::Read, Measure::Programs];

    fn worth(self) -> f64 {
        match self {
            Measure::Core => 36e6,
            Measure::Read => 200e6,
            Measure::Programs => 200.0,
            Measure::Middle => 100.0,
        }
    }

    fn of(self, cost: &Cost) -> f64 {
        (match self {
            Measure::Core => cost.core_us(),
            Measure::Read => cost.read,
            Measure::Programs => cost.programs,
            Measure::Middle => 0,
        }) as f64
    }

    /// `amount` in words.
    fn said(self, amount: f64) -> String {
        match self {
            Measure::Core => format!("{:.1} s of processor time", amount / 1e6),
            Measure::Read => format!("{:.0} MB read", amount / 1e6),
            Measure::Programs => format!("{amount:.0} programs started"),
            Measure::Middle => format!("{amount:.0} ms in the middle"),
        }
    }
}

/// What costs something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Costed {
    /// The daemon in all: no request's code is all of it.
    Whole,
    /// A part of it: `duty offers`, `route stages.read`.
    Part(String),
    /// A command: `pr state`.
    Command(String),
}

impl Costed {
    /// Whether `file` is code of it, by its name: `lastmerge.rs` and `last_merge.rs` are of `duty last-merge`.
    fn is_of(&self, file: &str) -> bool {
        let plain = |text: &str| text.replace(['-', '_'], "");
        let name = match self {
            Costed::Whole => None,
            Costed::Part(part) => part.split([' ', '.']).nth(1),
            Costed::Command(command) => command.split(' ').next(),
        };
        let Some(name) = name.map(plain) else {
            return false
        };
        let code = file
            .strip_suffix(".rs")
            .filter(|file| file.contains("/src/"));
        code.is_some_and(|code| code.split('/').any(|part| plain(part) == name))
    }
}

impl fmt::Display for Costed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Costed::Whole => f.write_str("the whole daemon"),
            Costed::Part(part) => f.write_str(part),
            Costed::Command(command) => write!(f, "co {command}"),
        }
    }
}

/// What costs clearly more than in each version before.
#[derive(Clone, Debug, PartialEq)]
pub struct Costlier {
    /// What does.
    pub what: Costed,
    measure: Measure,
    /// The most of the versions before.
    before: f64,
    now: f64,
    /// The same for each command that ran in the stretch; none for a command's own time.
    each: Option<(f64, f64)>,
}

impl fmt::Display for Costlier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "- **{}:** {}, ", self.what, self.measure.said(self.now))?;
        if self.before == 0.0 {
            return f.write_str("none before");
        }
        write!(f, "before {}", self.measure.said(self.before))?;
        let Some((before, now)) = self.each else {
            return Ok(())
        };
        write!(
            f,
            "; {:.1} times as much for each command that ran",
            now / before
        )
    }
}

/// The first full stretch of a version and those of the versions before it.
pub struct Compared {
    /// Those of the versions before, the last version first and each one's first stretch before its later ones; never empty.
    pub before: Vec<Stretch>,
    /// The version's.
    pub now: Stretch,
    /// The parts that some version before never ran, each with the last stretches in which it ran. One that never ran
    /// before the version is new, and none of them.
    pub(crate) seldom: BTreeMap<String, Vec<Stretch>>,
}

impl Compared {
    /// The parts that some version before lacks and that cost enough in one of the stretches to be told.
    pub(crate) fn lacked(&self) -> BTreeSet<String> {
        let parts = self
            .before
            .iter()
            .chain([&self.now])
            .flat_map(|stretch| &stretch.parts);
        let dear = parts.filter(|(_, cost)| {
            Measure::OF_A_PART
                .iter()
                .any(|measure| measure.of(cost) >= measure.worth())
        });
        let lacked = dear.filter(|(part, _)| {
            self.versions()
                .any(|own| !own.iter().any(|one| one.parts.contains_key(*part)))
        });
        lacked.map(|(part, _)| part.clone()).collect()
    }

    /// What `what` cost in `stretch`: the whole daemon without the parts that seldom run, which come into one stretch and not
    /// into another whichever version serves.
    fn cost_in(&self, stretch: &Stretch, what: &Costed) -> Cost {
        let cost = stretch.cost_of(what);
        match what {
            Costed::Whole => self
                .seldom
                .keys()
                .filter_map(|part| stretch.parts.get(part))
                .fold(cost, |rest, part| rest.without(*part)),
            Costed::Part(_) | Costed::Command(_) => cost,
        }
    }

    /// The stretches that `what` is set against.
    fn against(&self, what: &Costed) -> impl Iterator<Item = &Stretch> {
        let seldom = match what {
            Costed::Part(part) => self.seldom.get(part),
            Costed::Whole | Costed::Command(_) => None,
        };
        self.before.iter().chain(seldom.into_iter().flatten())
    }

    /// How the parts that seldom run are compared, by name; none where there are none.
    pub fn aside(&self) -> Option<String> {
        let parts: Vec<&str> = self.seldom.keys().map(String::as_str).collect();
        (!parts.is_empty()).then(|| {
            format!(
                "Not in each of these versions: {}. Such a part is set against the last times it ran, up to a week back, and \
                 the whole daemon is compared without it.",
                parts.join(", ")
            )
        })
    }

    /// What costs clearly more, the most times as much first: a stretch of it, and that stretch's share for each command that
    /// ran, so neither more commands nor fewer make a part costlier.
    pub fn costlier(&self) -> Vec<Costlier> {
        let parts = self.now.parts.keys().cloned().map(Costed::Part);
        let mut found = Vec::new();
        for what in parts.chain([Costed::Whole]) {
            found.extend(Measure::OF_A_PART.iter().filter_map(|&measure| {
                let pace = |stretch: &Stretch| {
                    let cost = measure.of(&self.cost_in(stretch, &what));
                    (cost * stretch.times(), cost / stretch.runs().max(1) as f64)
                };
                let now = pace(&self.now);
                let before = self
                    .against(&what)
                    .map(pace)
                    .fold((0.0, 0.0), |most: (f64, f64), one| {
                        (most.0.max(one.0), most.1.max(one.1))
                    });
                let more = now.0 - before.0 >= measure.worth()
                    && now.0 >= before.0 * TIMES
                    && now.1 >= before.1 * TIMES;
                more.then(|| Costlier {
                    what: what.clone(),
                    measure,
                    before: before.0,
                    now: now.0,
                    each: (before.0 > 0.0).then_some((before.1, now.1)),
                })
            }));
        }
        for (command, times) in &self.now.commands {
            if times.len() < RUNS {
                continue;
            }
            let earlier = self
                .before
                .iter()
                .filter_map(|stretch| stretch.commands.get(command));
            let Some(before) = earlier
                .filter(|times| times.len() >= RUNS)
                .map(|times| Middle::of(times).middle)
                .max()
            else {
                continue;
            };
            let (before, now) = (f64::from(before), f64::from(Middle::of(times).middle));
            if now - before >= Measure::Middle.worth() && now >= before * TIMES {
                found.push(Costlier {
                    what: Costed::Command(command.clone()),
                    measure: Measure::Middle,
                    before,
                    now,
                    each: None,
                });
            }
        }
        let times = |costlier: &Costlier| costlier.now / costlier.before.max(1.0);
        found.sort_by(|a, b| times(b).total_cmp(&times(a)));
        found
    }

    /// What a team lead hears where the middle of `own`, stretches of the version, costs clearly more processor time than that
    /// of all the stretches before, by the stretch and by the command that ran; none where the first one told it already. The
    /// parts that seldom run count here: a stretch without them is one of those in the middle.
    pub(crate) fn rise(&self, own: &[Stretch]) -> Option<Tell> {
        let is_told =
            |one: &Costlier| one.what == Costed::Whole && one.measure == Measure::Core;
        if self.before.len() < own.len() || self.costlier().iter().any(is_told) {
            return None;
        }
        let middle = |stretches: &[Stretch], of: fn(&Stretch) -> f64| {
            let mut costs: Vec<f64> = stretches.iter().map(of).collect();
            costs.sort_by(f64::total_cmp);
            costs.get(costs.len() / 2).copied().unwrap_or_default()
        };
        let paces: [fn(&Stretch) -> f64; 2] = [
            |one| one.whole.core_us() as f64 * one.times(),
            |one| one.whole.core_us() as f64 / one.runs().max(1) as f64,
        ];
        let [before, each_before] = paces.map(|pace| middle(&self.before, pace));
        let [now, each_now] = paces.map(|pace| middle(own, pace));
        let is_more = now - before >= Measure::Core.worth()
            && now >= before * TIMES
            && each_now >= each_before * TIMES;
        let rise = is_more.then(|| Costlier {
            what: Costed::Whole,
            measure: Measure::Core,
            before,
            now,
            each: (each_before > 0.0).then_some((each_before, each_now)),
        })?;
        let text = format!(
            "co {} costs clearly more all the time: the middle of its first {} full eight minutes against the middle of those \
             of the versions before it ({}):\n{rise}\nFind out why, and mend it or answer why it is worth that. `co costs` \
             shows all of it.",
            self.now.version,
            own.len(),
            self.earlier(),
        );
        Some(Tell::act(TEAM_LEAD.to_owned(), text, Wake::Now))
    }

    /// The stretches of each version before.
    fn versions(&self) -> impl Iterator<Item = &[Stretch]> {
        self.before.chunk_by(|a, b| a.version == b.version)
    }

    /// The versions before, by name.
    pub fn earlier(&self) -> String {
        let names = self.versions().map(|own| own[0].version.as_str());
        names.collect::<Vec<_>>().join(", ")
    }

    /// The commits since the last version before with their files, as `program` tells; none where either is a development
    /// build. Those of a version that served for no full stretch are among them.
    pub(crate) fn brought(
        &self,
        program: Option<&dyn Program>,
    ) -> Result<Vec<Arrived>, GitHubError> {
        let last = self
            .before
            .first()
            .and_then(|stretch| stretch.commit.as_ref());
        match (program, last) {
            (Some(program), Some(before)) => program.brought(before),
            _ => Ok(Vec::new()),
        }
    }

    /// The messages: to each member the costlier parts whose code their requests, some of `brought`, changed, and to a
    /// team lead those that nobody's did.
    pub(crate) fn tells(
        &self,
        brought: &[Brought],
        staff: &KeptStaff,
    ) -> Result<Vec<Tell>, CostsError> {
        let costlier = self.costlier();
        let mut to: BTreeMap<String, Vec<(Option<PullRequestRef>, String)>> =
            BTreeMap::new();
        for one in &costlier {
            let of = |brought: &&Brought| {
                brought.files.iter().any(|file| one.what.is_of(file))
            };
            let changed: Vec<&Brought> = brought.iter().filter(of).collect();
            let authors = staff.read(|index, roster| {
                let author = |brought: &&Brought| {
                    let task = index.task_of(&(&brought.pr).into()).ok().flatten()?;
                    let member = task.member_id(task.prs.get(&brought.pr)?);
                    let here = roster.by_session(member).is_some();
                    here.then(|| {
                        (
                            member.to_owned(),
                            brought.pr.clone(),
                            format!("{one}\n  Changed by {}", brought.pr),
                        )
                    })
                };
                changed.iter().filter_map(author).collect::<Vec<_>>()
            })?;
            if authors.is_empty() {
                to.entry(TEAM_LEAD.to_owned())
                    .or_default()
                    .push((None, one.to_string()));
            }
            for (author, pr, line) in authors {
                to.entry(author).or_default().push((Some(pr), line));
            }
        }
        let aside = self.aside().map(|aside| format!("\n{aside}"));
        let aside = aside.unwrap_or_default();
        let tell = |(address, lines): (String, Vec<(Option<PullRequestRef>, String)>)| {
            let (prs, lines): (Vec<_>, Vec<_>) = lines.into_iter().unzip();
            let text = format!(
                "co {} costs clearly more in its first eight minutes than each version before it ({}) in any that \
                 it served:\n{}{aside}\nFind out why, and mend it or answer why it is worth that. `co costs` shows all of it.",
                self.now.version,
                self.earlier(),
                lines.join("\n")
            );
            Tell::act(
                To::piece(address, prs.into_iter().flatten()),
                text,
                Wake::Now,
            )
        };
        Ok(to.into_iter().map(tell).collect())
    }
}

/// The middle and the slowest of some times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Middle {
    pub(crate) middle: u32,
    pub(crate) slowest: u32,
}

impl Middle {
    pub(crate) fn of(times: &[u32]) -> Middle {
        let mut times = times.to_vec();
        times.sort_unstable();
        Middle {
            middle: times.get(times.len() / 2).copied().unwrap_or_default(),
            slowest: times.last().copied().unwrap_or_default(),
        }
    }
}
