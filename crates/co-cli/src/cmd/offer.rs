//! Which members the daemon's offer of a free plan row reaches.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
    mem,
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
    CompanySession,
    Doing,
    Presence,
    Refusal,
    TaskId,
};
use co_ledger::times::WaitsEnd;
use co_messages::messages::record::{
    Matter,
    Wake,
};
use co_review::{
    at_work::{
        AtRest,
        SENT_BACK,
    },
    beside::SmallRows,
    free::FreeRow,
    last_row::{
        MembersNow,
        Turn,
    },
    member_now::MemberNow,
    next_piece::{
        Looking,
        OnTheWay,
        PieceAsk,
    },
    plan::Freed,
    untaken::{
        self,
        Untaken,
    },
};
use co_store::{
    Row,
    called::{
        self,
        called,
    },
    order::Subtask,
    roster::Member,
    store::Store,
};
use co_watch::{
    calls::KnowsSizes as _,
    duty::Tell,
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
    waitends::Staying,
};
use jiff::Timestamp;

use super::{
    daemon::pressing::LiveLooks,
    msg::ring::Machine,
};

/// So many rows one member hears of at once, as when the owner's hold ends: it hears of the others as its turns end.
const AT_ONCE: usize = 5;
/// What a member hears that begins an empty conversation once its wait is over.
const WAITED: &str = "What your row waits for has not come yet, so you may take another one: `co take` lists the free rows.";

/// The offer of a freed row: the row, its role and its take line, then the row
/// as written, then the small rows for the same pull request, and who else hears of it.
pub struct Offered<'a> {
    /// Why its reader is free, where that is known.
    pub rest: Option<AtRest>,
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
        if let Some(rest) = &self.rest {
            writeln!(f, "{rest}")?;
        }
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
/// to work on hears nothing, nor does one that has to begin an empty conversation first.
pub struct Idle<'m> {
    /// How each stands, by its session.
    now: BTreeMap<String, MemberNow>,
    /// The sessions of those at work, and of those that begin an empty conversation first.
    busy: BTreeSet<String>,
    /// The sessions of those whose rows all wait for an answer that no plan names.
    asked: BTreeSet<String>,
    cuts: Box<dyn Cuts + 'm>,
}

impl<'m> Idle<'m> {
    /// The members as they stand `now`, but for those with a row to work on that `machine` reads at work or stopped, and
    /// those that begin an empty conversation first, whose sessions are `fresh`. Those that `asked` have no such row, so
    /// one of them hears with its session down too. Where the sessions do not read, each member with a
    /// row to work on counts as at work.
    fn of(
        now: BTreeMap<String, MemberNow>,
        asked: BTreeSet<String>,
        fresh: impl Iterator<Item = String>,
        machine: &'m Machine,
    ) -> Idle<'m> {
        let busy = now.iter().filter(|(_, now)| !now.rests());
        let mut busy: BTreeSet<String> =
            busy.map(|(session, _)| session.clone()).collect();
        if !busy.is_empty() {
            match machine.records() {
                Ok(sessions) => {
                    busy.retain(|member| match machine.presence(member, &sessions) {
                        Presence::Idle | Presence::Headless => false,
                        Presence::Down => !asked.contains(member),
                        Presence::Working | Presence::Stuck | Presence::Off => true,
                    })
                }
                Err(error) => {
                    tracing::warn!(%error, "the offers count each member with an open row as at work")
                }
            }
        }
        busy.extend(fresh);
        Idle {
            now,
            busy,
            asked,
            cuts: machine.cuts(),
        }
    }

    /// Whether an offer reaches `member`.
    pub fn hears(&self, member: &Member) -> bool {
        let running = |session: CompanySession| !self.cuts.cut(&session);
        let fits = self.now.get(&member.session).is_some_and(|now| {
            let free = match now.doing() {
                Doing::Free => true,
                Doing::Works => self.asked.contains(&member.session),
            };
            free && now.put_to_rest.is_none()
        });
        fits && !self.busy.contains(&member.session)
            && member.session.parse().is_ok_and(running)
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
}

impl Offering for LiveOffers {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        let store = self.store.reading();
        let roster = store.roster()?;
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        let MembersNow {
            now,
            asked,
            turns,
            small,
        } = company.members_now(&roster)?;
        let mut round = Round {
            idle: Idle::of(
                now,
                asked,
                company.awaiting_fresh(&roster, None)?.into_keys(),
                &self.machine,
            ),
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
        let offers = offers.collect();
        let told = mem::take(&mut round.told);
        drop(round);
        if company.offered(&told).is_err() {
            // One task that does not read keeps the offers of no other from being recorded.
            for one in told.chunks(1) {
                if let Err(error) = company.offered(one) {
                    tracing::warn!(%error, "co daemon: an offer is not recorded, so its member may hear of it again");
                }
            }
        }
        Ok(offers)
    }

    fn asks_steps(&self) -> bool {
        self.looks.settings().config.routing.asks_steps
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        let set = self.looks.settings();
        Ok(self.looks.company(&set).asks_before_code())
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
        let tells = words
            .into_iter()
            .map(|word| Tell::notice(word.member, word.text, Wake::Ride));
        Ok(tells.collect())
    }
}

impl Staying for LiveOffers {
    fn ends(&self) -> Result<WaitsEnd, Refusal> {
        let set = self.looks.settings();
        let roster = self.store.reading().roster()?;
        Ok(self.looks.company(&set).waits_end(&roster)?)
    }

    fn after(&self, member: &str, now: Timestamp) -> Result<Option<String>, Refusal> {
        let sessions = self.machine.records().map_err(Refusal::of)?;
        let cut = |session: CompanySession| self.machine.cuts().cut(&session);
        match self.machine.presence(member, &sessions) {
            Presence::Idle | Presence::Headless | Presence::Down => {}
            Presence::Working | Presence::Stuck | Presence::Off => return Ok(None),
        }
        let roster = self.store.reading().roster()?;
        let Some(member) = roster.by_session(member) else {
            return Ok(None);
        };
        if member.session.parse().is_ok_and(cut) {
            return Ok(None);
        }
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        let named = &set.config.routing.next_piece;
        if roster.rest_of(&member.name).is_some()
            || !named.serves(&member.name, &member.role)
        {
            return Ok(None);
        }
        // Any message has it begin the empty conversation, in which it hears of its next piece.
        if !company
            .awaiting_fresh(&roster, Some(&member.session))?
            .is_empty()
        {
            return Ok(Some(WAITED.to_owned()));
        }
        let each = company.moves.moves();
        let piece = company.next_piece(&Looking {
            member,
            ask: PieceAsk::Ended,
            moves: &each.of(member),
            on_the_way: &OnTheWay::default(),
            now,
        })?;
        let Some(piece) = piece.map(|piece| piece.given(member)) else {
            return Ok(None);
        };
        company.piece_reached(&piece)?;
        Ok(Some(piece.line))
    }
}

/// The offers that go out together.
struct Round<'m> {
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
    /// Whether `member` can hear of `one` in this round.
    fn hears(&self, member: &Member, one: &Vacancy<'_>) -> bool {
        let key = (
            member.session.clone(),
            (one.task.id.clone(), one.row.id().to_owned()),
        );
        let heard = self.given.contains(&key) || one.heard.contains(&member.session);
        let full = self
            .heard
            .get(&member.session)
            .is_some_and(|rows| *rows >= AT_ONCE);
        !heard && !full && self.idle.hears(member)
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
        let mut hearers: Vec<&Member> = others
            .into_iter()
            .filter(|member| round.hears(member, one))
            .collect();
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
        let of = task.map(|task| {
            Matter::Row(Subtask {
                task,
                row: one.row.id().to_owned(),
            })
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
                rest: round.idle.now.get(&member.session).map(MemberNow::at_rest),
                task: &one.task.id,
                freed,
                reopened: row.reopened.as_deref(),
                beside,
                hearers: &names,
                co: &self.co,
            }
            .to_string();
            Tell {
                of: of.clone(),
                ..Tell::notice(&member.session, text, Wake::Now).personal()
            }
        });
        Offer::Told(tells.collect())
    }
}
