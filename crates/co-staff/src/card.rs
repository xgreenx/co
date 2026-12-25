//! The card a standing member reads at start and after each compaction: its role card at main's head, its loop, and
//! its persona when it has one.

use std::fmt;

use co_core::company::OWNER;
use co_core::{Build, CompanyRoles, ConfigError, MANAGER, Never};
use co_roles::roles::{Part, Templates};
use co_store::called::called;
use co_store::roster::{CLAUDE, Member};

/// The words a free row's offer opens with when it cites a decision the owner took within [`ASKED_HOURS`].
pub const RECENT_ASK: RecentAsk = RecentAsk;

/// [`RECENT_ASK`], printed with the owner's name.
#[derive(Clone, Copy, Debug)]
pub struct RecentAsk;

impl fmt::Display for RecentAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{OWNER}'s recent ask")
    }
}

/// How recently the owner took a decision for a free row citing it to go first: a day, so one taken late on a UTC day
/// keeps its place past midnight.
pub const ASKED_HOURS: u32 = 24;

/// A standing member's card, with what the build's tables say of its role.
#[derive(Clone, Debug)]
pub struct Card<'m> {
    member: &'m Member,
    /// Whether its role's prompt is a company brief, not the owner's card.
    briefed: bool,
    /// Whether it reviews as a seat, in its own session with typed findings: a Claude member of a `reviews.toml` seat.
    seat: bool,
    /// The limit that keeps it from every review seat, in words.
    seatless: Option<String>,
    /// Its paragraphs.
    templates: Templates,
}

impl<'m> Card<'m> {
    /// The card of `member`, its role read in the build's `roles.toml` and `reviews.toml`, its limits in
    /// `limits.toml`.
    pub fn of(member: &'m Member, build: &Build) -> Result<Card<'m>, ConfigError> {
        let position = CompanyRoles::position_of(&member.role);
        let limits = build.limits()?;
        let seatless = limits.of(&member.name).find(|limit| limit.never == Never::Reviews);
        Ok(Card {
            member,
            briefed: build.briefed(&member.role)?,
            seat: member.harness == CLAUDE && build.seats()?.iter().any(|seat| seat == position),
            seatless: seatless.map(ToString::to_string),
            templates: Templates::of(build),
        })
    }

    /// `part` with `values` in its blanks, no text where the checkout's file cannot be read.
    fn part(&self, part: Part, values: &[(&str, &str)]) -> String {
        self.templates.shown(part, values).unwrap_or_default()
    }

    /// The card at `pin`, main's head, naming `co` as the command the member runs; a wake's loop has no wait, since
    /// the wake ends with its turn.
    pub fn text(&self, pin: &str, co: &str, in_wake: bool) -> String {
        let (card, step) = match self.briefed {
            true => (self.contractor(pin, co, in_wake), Part::ANGLE),
            false => (self.standing(pin, co, in_wake), Part::PERSONA),
        };
        let persona = &self.member.persona;
        match persona.is_empty() {
            true => card,
            false => card + &self.line(step, &[("persona", persona)]),
        }
    }

    /// `part` as whole lines of the card.
    fn line(&self, part: Part, values: &[(&str, &str)]) -> String {
        match self.templates.shown(part, values) {
            Some(text) => text + "\n",
            None => String::new(),
        }
    }

    /// `part`, the card's frame, or its first two steps alone where the frame cannot be read.
    fn frame(&self, part: Part, values: &[(&str, &str)], read: &str, run: &str) -> String {
        match self.line(part, values) {
            frame if frame.is_empty() => format!("{read}2. {run}\n"),
            frame => frame,
        }
    }

    /// The loop of a member whose role is a company brief: it runs what each ask names and reports to the manager
    /// alone.
    fn contractor(&self, pin: &str, co: &str, in_wake: bool) -> String {
        let act = format!(
            "run what each ask names, and report with `{co} msg send {manager} --body-file <file>`; the {manager} is the \
             only member you message",
            manager = called(MANAGER)
        );
        let (run, idle) = self.waits(co, &act, in_wake);
        let read = self.read(pin, co);
        let role = called(&self.member.role).to_string();
        let values = [
            ("name", self.member.name.as_str()),
            ("role", &role),
            ("read", &read),
            ("run", &run),
            ("skills", &self.skills()),
            ("idle", &idle),
            ("stop", &self.part(Part::STOP, &[("co", co)])),
        ];
        self.frame(Part::CONTRACTOR, &values, &read, &run)
    }

    /// The loop of a member holding the owner's card.
    fn standing(&self, pin: &str, co: &str, in_wake: bool) -> String {
        let act = format!(
            "do the work each message asks, answer its sender with `{co} msg send <sender> --re <id> --body-file -`, \
             adding `--notice` when nothing waits on it and `--ask` when it asks something or gives new work, or with `{co} \
             msg taken <id>` alone when you have no more to say than that you have it; an answer to your own message \
             needs none back"
        );
        let (run, idle) = self.waits(co, &act, in_wake);
        let read = self.read(pin, co);
        let role = called(&self.member.role).to_string();
        let values = [
            ("name", self.member.name.as_str()),
            ("role", &role),
            ("co", co),
            ("read", &read),
            ("run", &run),
            ("load", &self.part(Part::LOAD, &[])),
            ("skills", &self.skills()),
            ("review", &self.review(co)),
            ("tags", &self.part(Part::TAGS, &[])),
            ("components", &self.part(Part::COMPONENTS, &[])),
            ("take", &self.take(co)),
            ("idle", &idle),
            ("stop", &self.part(Part::STOP, &[("co", co)])),
        ];
        self.frame(Part::STANDING, &values, &read, &run)
    }

    /// Step 1, which re-reads the role card at `pin`. Claude Code cuts a long command's output to a preview, so there
    /// the member reads the file with the Read tool.
    fn read(&self, pin: &str, co: &str) -> String {
        let how = match self.member.harness == CLAUDE {
            true => "in full with the Read tool, not `cat`,",
            false => "in full",
        };
        let values = [
            ("co", co),
            ("pin", pin),
            ("name", &self.member.name),
            ("role", &self.member.role),
            ("how", how),
        ];
        self.line(Part::READ, &values)
    }

    /// How the member reads skills, after its loop step: only Claude Code has a Skill tool and a skill listing.
    fn skills(&self) -> String {
        match self.member.harness == CLAUDE {
            true => format!(" {}", self.part(Part::SKILLS, &[])),
            false => String::new(),
        }
    }

    /// How the member records a review: a seat's as typed findings from its own session, any other by typing it.
    fn review(&self, co: &str) -> String {
        let typed = format!(
            "`{co} verdict <task> <PR link> approve|changes --sha <head> --body-file -` with your findings on standard \
             input"
        );
        let how = match self.seat {
            true => {
                let own = self.part(Part::OWN_SESSION, &[("co", co)]);
                self.part(Part::SEAT, &[("own", &own), ("typed", &typed)])
            }
            false => format!("{typed}."),
        };
        let review = self.part(Part::REVIEW, &[("how", &how)]);
        match &self.seatless {
            Some(limit) => format!(
                "{review} {name} {limit}, so you fill no review seat: your verdict on another's pull request is recorded and \
                 shown, and neither fills a place nor holds a merge.",
                name = self.member.name
            ),
            None => review,
        }
    }

    /// How a Claude member takes a free row of its role, before it idles; one in another harness takes none.
    fn take(&self, co: &str) -> String {
        if self.member.harness != CLAUDE {
            return "With nothing in your inbox, ".to_owned();
        }
        let values = [
            ("co", co),
            ("recent_ask", &RECENT_ASK.to_string()),
            ("hours", &ASKED_HOURS.to_string()),
        ];
        self.part(Part::TAKE, &values)
    }

    /// How the member takes its messages and does what `act` says with each, and what it does with none. Claude Code's
    /// hooks bring a Claude member the messages themselves, except in a wake; any other reads its inbox.
    fn waits(&self, co: &str, act: &str, in_wake: bool) -> (String, String) {
        if in_wake {
            return (
                format!("This run is a wake: run `{co} msg inbox`, {act}, then end your turn."),
                "end your turn: the watcher wakes you for the next message.".to_owned(),
            );
        }
        let wait = format!(
            "Run `{co} msg wait` as a background command, with no `--timeout`, if none of yours runs yet (one outlives \
             a cleared conversation): it exits on a message, while a member's notice rides with the next one. When it \
             exits, "
        );
        let run = match self.member.harness == CLAUDE {
            true => format!(
                "Company messages come with their text, beside a prompt or with a tool result, and count as read: \
                 {act}. {wait}run it again, and the message comes with that call."
            ),
            false => format!("{wait}run `{co} msg inbox`, {act}, then run `{co} msg wait` again."),
        };
        (
            run,
            "stay idle: the wait costs nothing, and the watcher wakes you if your session is down.".to_owned(),
        )
    }
}
