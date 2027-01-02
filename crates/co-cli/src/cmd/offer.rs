//! Which members the daemon's offer of a free plan row reaches.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::{
    Body,
    Build,
    ChangeName,
    CompanyRoles,
    CompanySession,
    Doing,
    Presence,
    Refusal,
    TaskId,
};
use co_messages::messages::record::{
    Matter,
    Wake,
};
use co_review::{
    at_work::SENT_BACK,
    beside::SmallRows,
    free::FreeRow,
    last_row::{
        MembersNow,
        Turn,
    },
    member_now::MemberNow,
    plan::Freed,
    untaken::{
        self,
        Untaken,
    },
};
use co_staff::harness::Launchers;
use co_store::{
    Row,
    action::Action,
    called::{
        self,
        called,
    },
    order::Subtask,
    roster::{
        Member,
        Roster,
    },
    store::Store,
    task::Task,
};
use co_watch::{
    calls::KnowsSizes as _,
    duty::{
        Tell,
        To,
    },
    lastmerge::RowEnds,
    resolved::{
        Offer,
        Offering,
        Vacancy,
    },
    ring::{
        Cuts,
        Processes as _,
    },
};

use super::{
    daemon::pressing::LiveLooks,
    msg::ring::Machine,
};

/// So many rows one member hears of at once, as when the owner's hold ends: it hears of the others as its turns end.
const AT_ONCE: usize = 5;

/// The offer of a freed row: the row, its role and its take line, then the row
/// as written, then the small rows for the same pull request, and who else hears of it.
pub struct Offered<'a> {
    /// The row's task.
    pub task: &'a str,
    /// The row, and who takes it.
    pub freed: &'a Freed,
    /// What a member found of it once it was done, which opened it again.
    pub reopened: Option<&'a str>,
    /// The small free rows that a take gives with it.
    pub beside: &'a [Row],
    /// The names of all who hear of it at once, whoever comes first in front.
    pub hearers: &'a [&'a str],
    /// The `co` a take line names.
    pub co: &'a Path,
}

impl fmt::Display for Offered<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (task, row) = (self.task, &self.freed.row);
        writeln!(
            f,
            "{task} row {} is free for a {}: run `{} take {task} {}{}`.",
            row.id(),
            called(&self.freed.free_for),
            self.co.display(),
            row.id(),
            self.beside
                .iter()
                .map(|row| format!(" --with {}", row.id()))
                .collect::<String>(),
        )?;
        if let Some(reopened) = self.reopened {
            writeln!(f, "It is {reopened}")?;
        }
        f.write_str(&called::row(&row.line))?;
        if !self.beside.is_empty() {
            let points = [row]
                .into_iter()
                .chain(self.beside)
                .filter_map(|row| row.points);
            let beside = self.beside.iter().map(|row| format!("`{}`", row.id()));
            write!(
                f,
                "\nThe take gives you these small ones for the same pull request too, {} points in all: {}.",
                points
                    .map(|points| u32::from(u8::from(points)))
                    .sum::<u32>(),
                beside.collect::<Vec<_>>().join(", ")
            )?;
        }
        if self.hearers.len() > 1 {
            let all = self.hearers.join(", ");
            write!(f, "\n{all} hear of it at once, and the first take gets it.")?;
        }
        write!(
            f,
            "\nNot for you: `{} take {task} {} --not \"<why>\"`. {SENT_BACK}",
            self.co.display(),
            row.id()
        )
    }
}

/// The members that no person stopped, that nobody put to rest and that have no row to work on now, or rest between two turns: what such a member
/// has open waits for somebody else. One whose session is down with a row
/// to work on hears nothing, nor does one whose chat has to come to another conversation first.
pub struct Idle<'m> {
    /// How each stands, by its session.
    now: BTreeMap<String, MemberNow>,
    /// The sessions of those at work.
    busy: BTreeSet<String>,
    /// Those of them whose turn waits for a person's answer, and may never end.
    stuck: BTreeSet<String>,
    /// The sessions of those whose rows all wait for an answer that no plan names.
    asked: BTreeSet<String>,
    cuts: Box<dyn Cuts + 'm>,
}

impl<'m> Idle<'m> {
    /// The members as they stand `now`, but for those with a row to work on that `machine` reads at work or
    /// stopped, and those without one in whose chat a turn runs, as for a review or a research, where they are among `named`: as
    /// it ends `co` names them their next piece, and an offer that came before would count as heard. Those that `asked` have no such row, so one of them hears
    /// with its session down too. Where the sessions do not read, each member with a row to work on counts as at work.
    fn of(
        now: BTreeMap<String, MemberNow>,
        asked: BTreeSet<String>,
        named: &BTreeSet<&str>,
        machine: &'m Machine,
    ) -> Idle<'m> {
        let sessions = machine.records().inspect_err(|error| {
            tracing::warn!(%error, "the offers count each member with an open row as at work");
        });
        let is_busy = |(member, now): &(&String, &MemberNow)| {
            let Ok(sessions) = &sessions else {
                return !now.rests();
            };
            match machine.presence(member, sessions) {
                Presence::Working | Presence::Stuck => {
                    !now.rests() || named.contains(member.as_str())
                }
                Presence::Down | Presence::Off => {
                    !now.rests() && !asked.contains(*member)
                }
                Presence::Idle | Presence::Headless => false,
            }
        };
        let busy = now.iter().filter(is_busy);
        let busy: BTreeSet<String> = busy.map(|(session, _)| session.clone()).collect();
        let is_stuck = |member: &&String| {
            let sessions = sessions.as_ref().ok();
            sessions.is_some_and(|all| machine.presence(member, all) == Presence::Stuck)
        };
        let stuck = busy.iter().filter(is_stuck).cloned().collect();
        Idle {
            now,
            busy,
            stuck,
            asked,
            cuts: machine.cuts(),
        }
    }

    /// Whether an offer reaches `member`, who has the row in work already where `is_on` says so.
    pub fn hears(&self, member: &Member, is_on: bool) -> bool {
        self.can_hear(member, is_on) && (is_on || !self.busy.contains(&member.session))
    }

    /// The same once the turn is over that may run in its chat.
    fn can_hear(&self, member: &Member, is_on: bool) -> bool {
        let running = |session: CompanySession| !self.cuts.cut(&session);
        let fits = self.now.get(&member.session).is_some_and(|now| {
            let free = match now.doing() {
                Doing::Free => true,
                Doing::Works => is_on || self.asked.contains(&member.session),
            };
            free && now.put_to_rest.is_none()
        });
        fits && member.session.parse().is_ok_and(running)
    }
}

/// The daemon's offers of the rows that somebody can take now.
pub struct LiveOffers {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The company's build folder, for its members' limits.
    pub build: Build,
    /// The tasks and the roster.
    pub store: Arc<Store>,
    /// The sessions of this computer.
    pub machine: Machine,
    /// The `co` a take line names.
    pub co: PathBuf,
    /// The launchers of the members that run another vendor's program.
    pub launchers: Launchers,
}

impl Offering for LiveOffers {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        let store = self.store.reading();
        let roster = store.roster()?;
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let MembersNow {
            now,
            asked,
            turns,
            small,
        } = company.members_now(&roster)?;
        let next_piece = &set.config.routing.next_piece;
        let named = roster.members().iter();
        let named = named.filter(|member| next_piece.serves(&member.name, &member.role));
        let named = named.map(|member| member.session.as_str()).collect();
        let mut round = Round {
            roster: &roster,
            idle: Idle::of(now, asked, &named, &self.machine),
            turns,
            first: BTreeSet::new(),
            sizes: HashMap::new(),
            heard: BTreeMap::new(),
            given: BTreeSet::new(),
            small,
            told: Vec::new(),
        };
        let offers = rows.iter().map(|one| {
            match Freed::of(one.row.clone(), one.task, &roster, &set.limits) {
                Some(freed) => self.offer(one, &freed, &mut round),
                None => Offer::Nobody(None),
            }
        });
        Ok(offers.collect())
    }

    fn asks_steps(&self) -> bool {
        self.looks.settings().config.routing.asks_steps
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        let set = self.looks.settings();
        Ok(self.looks.company(&set).asks_before_code())
    }

    fn startable(&self, members: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        let (launched, chats): (Vec<&Member>, Vec<&Member>) =
            members.iter().partition(|member| member.is_launched());
        let mut startable: BTreeSet<String> = launched
            .into_iter()
            .filter(|member| self.launchers.state(&member.name) == Presence::Idle)
            .map(|member| member.session.clone())
            .collect();
        if chats.is_empty() {
            return Ok(startable);
        }
        let sessions = match self.machine.records() {
            Ok(sessions) => sessions,
            Err(error) => {
                tracing::warn!(%error, "no member of Claude Code is called to a row");
                return Ok(startable);
            }
        };
        let cuts = self.machine.cuts();
        let waits = |member: &&Member| {
            let is_stopped = |session: CompanySession| cuts.cut(&session);
            let state = self.machine.presence(&member.session, &sessions);
            !matches!(state, Presence::Working | Presence::Stuck)
                && !member.session.parse().is_ok_and(is_stopped)
        };
        let waiting = chats.into_iter().filter(waits);
        startable.extend(waiting.map(|member| member.session.clone()));
        Ok(startable)
    }

    fn refusal(&self, task: &Task, row: &Row, member: &Member) -> Option<Refusal> {
        Freed::refusal(member, row, task, &self.looks.settings().limits)
    }

    fn at_work(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal> {
        let set = self.looks.settings();
        let now = self.looks.company(&set).each_now(roster)?.into_iter();
        let at_work = now.filter(|(_, now)| now.has_taken());
        Ok(at_work.map(|(session, _)| session).collect())
    }

    fn heard(&self, tells: &[&Tell]) {
        let rows = tells.iter().flat_map(|tell| {
            tell.names.iter().map(|row| untaken::OfferedRow {
                task: row.task.to_string(),
                row: row.row.clone(),
                member: tell.address.clone(),
            })
        });
        let rows: Vec<untaken::OfferedRow> = rows.collect();
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        if company.offered(&rows).is_err() {
            // One task that does not read keeps the offers of no other from being recorded.
            for one in rows.chunks(1) {
                if let Err(error) = company.offered(one) {
                    tracing::warn!(%error, "co daemon: an offer is not recorded, so its member may hear of it again");
                }
            }
        }
    }
}

impl RowEnds for LiveOffers {
    fn end(
        &self,
        task: &TaskId,
        row: &str,
        requests: &BTreeSet<ChangeName>,
    ) -> Result<Vec<Tell>, Refusal> {
        let set = self.looks.settings();
        let words = self.looks.company(&set).end_merged(task, row, requests)?;
        let tells = words.into_iter().map(|word| {
            let ended = Subtask {
                task: task.clone(),
                row: row.to_owned(),
            };
            Tell::notice(To::piece(word.member, [ended]), word.text, Wake::Ride)
        });
        Ok(tells.collect())
    }

    fn frees(&self, row: &Subtask) -> Result<bool, Refusal> {
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        Ok(company.leaves_whole(self.looks.github(), row)?)
    }
}

/// The offers that go out together.
struct Round<'m> {
    /// Whose chat is on which row.
    roster: &'m Roster,
    /// Who hears an offer.
    idle: Idle<'m>,
    /// Whose turn it is to hear of a row first, by session.
    turns: BTreeMap<String, Turn>,
    /// The sessions of the members whom an offer of this round names first.
    first: BTreeSet<String>,
    /// How long the conversations are of those among whom an offer chose, by session; none for one that is not known.
    sizes: HashMap<String, Option<u64>>,
    /// How many offers of this round reach each member, by session.
    heard: BTreeMap<String, usize>,
    /// The rows that went to a member beside another: its session, and the row behind the id of its task.
    given: BTreeSet<(String, (String, String))>,
    /// What goes beside a row.
    small: SmallRows<'m>,
    /// What each member hears of in this round.
    told: Vec<untaken::OfferedRow>,
}

impl Round<'_> {
    /// Whether the chat of `member` is on the row of `one`.
    fn is_on(&self, member: &Member, one: &Vacancy<'_>) -> bool {
        let task = one.task.id.parse();
        task.is_ok_and(|task| self.roster.is_on(member, &task, one.row.id()))
    }

    /// Whether `member` can hear of `one` in this round; `mends` says that they are named for it and their chat is on it.
    fn hears(&self, member: &Member, one: &Vacancy<'_>, mends: bool) -> bool {
        let key = (
            member.session.clone(),
            (one.task.id.clone(), one.row.id().to_owned()),
        );
        let heard = self.given.contains(&key) || one.heard.contains(&member.session);
        let full = self
            .heard
            .get(&member.session)
            .is_some_and(|rows| *rows >= AT_ONCE);
        !heard && !full && self.idle.hears(member, mends)
    }

    /// Reads by `machine` how long the conversations of `members` are, but for those known already.
    fn measure(&mut self, members: &[&Member], machine: &Machine) {
        let sessions = members.iter().map(|member| member.session.as_str());
        let new: BTreeSet<&str> = sessions
            .filter(|session| !self.sizes.contains_key(*session))
            .collect();
        if new.is_empty() {
            return;
        }
        let mut read = machine.sizes(&new);
        let sizes = new
            .into_iter()
            .map(|session| (session.to_owned(), read.remove(session)));
        self.sizes.extend(sizes);
    }
}

impl LiveOffers {
    /// The offer of each of `untaken`, in their order, to the next idle members who did not hear of it yet.
    pub fn to_others(&self, untaken: &[Untaken]) -> Result<Vec<Offer>, Refusal> {
        let rows: Vec<Vacancy<'_>> = untaken
            .iter()
            .map(|one| Vacancy {
                task: &one.task,
                row: &one.row,
                had: None,
                heard: one.heard.keys().cloned().collect(),
            })
            .collect();
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        self.offers(&rows)
    }

    /// The offer of `one` in `round` to the first of its takers, as many as the settings have hear of a row at a time.
    fn offer(&self, one: &Vacancy<'_>, freed: &Freed, round: &mut Round<'_>) -> Offer {
        let takers = match &freed.takers {
            Err(why) => {
                return Offer::Nobody(Some(format!(
                    "`co take` refuses it to anyone: {why}"
                )))
            }
            Ok(takers) if takers.is_empty() => {
                let over: Vec<String> =
                    freed.passed_over.iter().map(ToString::to_string).collect();
                return Offer::Nobody(
                    (!over.is_empty())
                        .then(|| format!("It passes over {}.", over.join("; "))),
                );
            }
            Ok(takers) => takers,
        };
        // Whoever let the row go is named first, while they can go on with it; for one given back, whoever goes on with its
        // open request. It is no offer for one who gave it back, nor for one who had it and did not let it go: that one
        // lost it to a lead, who meant it for somebody else.
        let left = one.task.row_lefts.get(one.row.id());
        let let_go = left
            .filter(|left| left.back.is_none())
            .map(|left| left.name.as_str());
        let first = let_go.or_else(|| Some(left?.handed_on.of(one.task).next()?.1));
        let lost = one.had.filter(|had| let_go != Some(*had));
        // Whoever had it last and lost it comes after the others.
        let took = one
            .task
            .events
            .iter()
            .rev()
            .find_map(|event| match &event.body {
                Body::Taken(taken) if Row::id_of(&taken.row) == one.row.id() => {
                    Some(&taken.member)
                }
                _ => None,
            });
        let others: Vec<&Member> = takers
            .iter()
            .filter(|member| Some(member.name.as_str()) != lost)
            .filter(|member| !one.task.gave_back(one.row.id(), &member.name))
            .collect();
        if let ([], Some(lost)) = (&others[..], lost) {
            return Offer::Nobody(Some(format!("Only {lost} could, who had it last.")));
        }
        let mends = |member: &Member| {
            Some(member.name.as_str()) == first && round.is_on(member, one)
        };
        let mut hearers: Vec<&Member> = others
            .iter()
            .copied()
            .filter(|member| round.hears(member, one, mends(member)))
            .collect();
        // Who did not hear of it yet and only ends a turn, or hears of enough others now, still can.
        let can_hear = |member: &&Member| {
            !one.heard.contains(&member.session)
                && !round.idle.stuck.contains(&member.session)
                && round.idle.can_hear(member, false)
        };
        if hearers.is_empty() {
            return match others.iter().any(can_hear) {
                true => Offer::Later,
                false => Offer::Exhausted,
            };
        }
        // Whoever mends it already hears of it alone.
        if let Some(mender) = hearers.iter().copied().find(|member| mends(member)) {
            hearers = vec![mender];
        }
        let row = (one.task.id.clone(), one.row.id().to_owned());
        let beside = round
            .given
            .iter()
            .filter(|(_, given)| *given == row)
            .count();
        let at_once = self.looks.settings().config.routing.calls_at_once.get();
        let places = at_once.saturating_sub(beside);
        if places == 0 {
            return Offer::Beside;
        }
        if hearers.len() > places {
            round.measure(&hearers, &self.machine);
        }
        hearers.sort_by_key(|member| {
            let named = round.first.contains(&member.session);
            let heard = round.heard.get(&member.session).copied();
            let size = round.sizes.get(&member.session).copied().flatten();
            let turn = round.turns.get(&member.session);
            (
                Some(member.name.as_str()) != first,
                Some(&member.session) == took,
                named,
                heard.unwrap_or_default(),
                size.unwrap_or(u64::MAX),
                turn.copied(),
            )
        });
        hearers.truncate(places);
        round
            .first
            .extend(hearers.first().map(|member| member.session.clone()));
        let row = FreeRow::of(one.task, one.row);
        let beside: Vec<Vec<Row>> = hearers
            .iter()
            .map(|member| {
                round.small.with(member, &row, &round.told).unwrap_or_else(|error| {
                    tracing::warn!(%error, "co daemon: an offer names no small rows beside it");
                    Vec::new()
                })
            })
            .collect();
        for (member, beside) in hearers.iter().zip(&beside) {
            let rows = [one.row].into_iter().chain(beside);
            round.told.extend(rows.map(|row| untaken::OfferedRow {
                task: one.task.id.clone(),
                row: row.id().to_owned(),
                member: member.session.clone(),
            }));
        }
        let names: Vec<&str> =
            hearers.iter().map(|member| member.name.as_str()).collect();
        let task = one.task.id.parse().ok();
        let at = task.map(|task| Subtask {
            task,
            row: one.row.id().to_owned(),
        });
        let tells = hearers.iter().zip(&beside).map(|(member, beside)| {
            let given = beside
                .iter()
                .map(|row| (one.task.id.clone(), row.id().to_owned()));
            round
                .given
                .extend(given.map(|row| (member.session.clone(), row)));
            *round.heard.entry(member.session.clone()).or_default() += 1;
            let text = Offered {
                task: &one.task.id,
                freed,
                reopened: row.reopened.as_deref(),
                beside,
                hearers: &names,
                co: &self.co,
            }
            .to_string();
            let to = match &at {
                Some(row) => {
                    let role = CompanyRoles::position_of(&member.role);
                    To::called(&member.session, Action::work(role, row.clone()))
                }
                None => To::from(&member.session),
            };
            let rows = at.iter().cloned().chain(beside.iter().filter_map(|row| {
                Some(Subtask {
                    task: at.as_ref()?.task.clone(),
                    row: row.id().to_owned(),
                })
            }));
            Tell {
                of: at.clone().map(Matter::Row),
                names: rows.collect(),
                ..Tell::notice(to, text, Wake::Now)
            }
        });
        Offer::Told(tells.collect())
    }
}
