//! The card a standing member reads at start and after each compaction: its role card at main's head, its loop, and
//! its persona when it has one.

use std::path::PathBuf;

use co_core::{
    Build,
    CompanyRoles,
    CompanySession,
    ConfigError,
    MANAGER,
};
use co_roles::roles::{
    Part,
    Templates,
};
use co_store::{
    called::called,
    roster::{
        CLAUDE,
        Member,
    },
};

use crate::doorbell::Doorbell;

/// How a Claude member gets its messages.
const BROUGHT: &str = "Company messages come with their text, beside a prompt or with a tool result, and count as read";

/// What brings a session its messages, which its card's loop follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    /// Nothing: it is a wake, which reads its messages and ends with its turn.
    Wake,
    /// The mod that listens on its socket. A Claude member's alone: any other reads its inbox after a wait.
    Mod,
    /// A `co msg wait` in its background.
    Wait,
}

impl Hears {
    /// What brings `member`, whose session is no wake, its messages now: the mod where one listens at `doorbell`. A
    /// member of another harness is not asked: its launcher takes any connection for a ring.
    pub fn of(member: &Member, doorbell: &Doorbell) -> Hears {
        let session = member.session.parse::<CompanySession>().ok();
        match session.filter(|_| member.harness == CLAUDE) {
            Some(session) if doorbell.is_heard(&session) => Hears::Mod,
            Some(_) | None => Hears::Wait,
        }
    }
}

/// A role card at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    /// The commit, main's head.
    pub pin: String,
    /// Its file; none where this checkout does not serve that commit yet, which `co roles card` does.
    pub file: Option<PathBuf>,
}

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
        Ok(Card {
            member,
            briefed: build.briefed(&member.role)?,
            seat: member.harness == CLAUDE
                && build.seats()?.iter().any(|seat| seat == position),
            seatless: build.seatless(&member.name)?.map(|limit| limit.to_string()),
            templates: Templates::of(build),
        })
    }

    /// `part` with `values` in its blanks, no text where the checkout's file cannot be read.
    fn part(&self, part: Part, values: &[(&str, &str)]) -> String {
        self.templates.shown(part, values).unwrap_or_default()
    }

    /// The card with the role card `pinned`, naming `co` as the command the member runs, for a session that `hears`
    /// of its messages so.
    pub fn text(&self, pinned: &Pinned, co: &str, hears: Hears) -> String {
        let (part, act, step) = match self.briefed {
            true => (
                Part::CONTRACTOR,
                format!(
                    "run what each ask names, and answer it with your report, `{co} msg send {manager} --re <id> \
                     --body-file <file>`; the {manager} is the only member you message",
                    manager = called(MANAGER)
                ),
                Part::ANGLE,
            ),
            false => (
                Part::STANDING,
                format!(
                    "do the work each message asks, answer its sender with `{co} msg send <sender> --re <id> \
                     --body-file -`, adding `--notice` when nothing waits on it (whoever asked for words is woken all the \
                     same) and `--ask` when it asks something or gives new work, or with `{co} msg taken <id>` alone \
                     when you have no more to say than that you have it; an answer to your own message needs none back"
                ),
                Part::PERSONA,
            ),
        };
        let (run, idle) = self.waits(co, &act, hears);
        let read = self.read(pinned, co);
        let role = called(&self.member.role).to_string();
        let skills = self.skills();
        let stop = self.part(Part::STOP, &[("co", co)]);
        let standing = (!self.briefed).then(|| {
            (
                self.part(Part::LOAD, &[]),
                self.review(co),
                self.part(Part::TAGS, &[]),
                self.part(Part::COMPONENTS, &[]),
                self.take(co),
            )
        });
        let code = match self.templates.names_code(part) {
            true => self.part(Part::CODE, &[]),
            false => String::new(),
        };
        let mut values = vec![
            ("code", code.as_str()),
            ("name", self.member.name.as_str()),
            ("role", &role),
            ("read", &read),
            ("run", &run),
            ("skills", &skills),
            ("idle", &idle),
            ("stop", &stop),
        ];
        if let Some((load, review, tags, components, take)) = &standing {
            values.extend([
                ("co", co),
                ("load", load.as_str()),
                ("review", review.as_str()),
                ("tags", tags.as_str()),
                ("components", components.as_str()),
                ("take", take.as_str()),
            ]);
        }
        let card = self.frame(part, &values, &read, &run);
        let persona = &self.member.persona;
        match persona.is_empty() {
            true => card,
            false => card + &self.line(step, &[("persona", persona)]),
        }
    }

    /// What the member reads after its card where a compaction shortened its conversation; empty where the checkout's
    /// file cannot be read, which `co settings check` tells.
    pub fn compacted(&self) -> String {
        self.line(Part::COMPACTED, &[])
    }

    /// `part` as whole lines of the card.
    fn line(&self, part: Part, values: &[(&str, &str)]) -> String {
        match self.templates.shown(part, values) {
            Some(text) => text + "\n",
            None => String::new(),
        }
    }

    /// `part`, the card's frame, or its first two steps alone where the frame cannot be read.
    fn frame(
        &self,
        part: Part,
        values: &[(&str, &str)],
        read: &str,
        run: &str,
    ) -> String {
        match self.line(part, values) {
            frame if frame.is_empty() => format!("{read}2. {run}\n"),
            frame => frame,
        }
    }

    /// Step 1, which reads the role card `pinned`: by its file, or by the command that names it. Claude Code cuts a long
    /// command's output to a preview, so there
    /// the member reads the file with the Read tool.
    fn read(&self, Pinned { pin, file }: &Pinned, co: &str) -> String {
        let how = match self.member.harness == CLAUDE {
            true => "in full with the Read tool, not `cat`,",
            false => "in full",
        };
        let card = match file {
            Some(file) => format!("`{}`", file.display()),
            None => format!("the file that `{co} roles card` names"),
        };
        let values = [
            ("card", card.as_str()),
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

    /// How the member takes a free row of its role, before it idles; one that runs another vendor's program takes none.
    fn take(&self, co: &str) -> String {
        if self.member.is_launched() {
            return "With nothing in your inbox, ".to_owned();
        }
        self.part(Part::TAKE, &[("co", co)])
    }

    /// How the member takes its messages and does what `act` says with each, and what it does with none. Claude Code's
    /// hooks bring a Claude member the messages themselves, except in a wake; any other reads its inbox.
    /// A wait does no more there than start their turn, which the mod does where it listens.
    fn waits(&self, co: &str, act: &str, hears: Hears) -> (String, String) {
        if hears == Hears::Wake {
            return (
                format!(
                    "This run is a wake: run `{co} msg inbox`, {act}, then end your turn."
                ),
                "end your turn: the watcher wakes you for the next message.".to_owned(),
            );
        }
        // What brings a message says beside it how to answer.
        let act = match self.member.harness == CLAUDE && !self.briefed {
            true => "do the work each asks",
            false => act,
        };
        if self.member.harness == CLAUDE && hears == Hears::Mod {
            return (
                format!("{BROUGHT}: {act}."),
                "stay idle: a message for you starts your turn, and the watcher wakes you if your session is down."
                    .to_owned(),
            );
        }
        let wait = format!(
            "Run `{co} msg wait` as a background command, with no `--timeout`: where one of yours still runs, it says \
             so and ends, and you keep that one. When it exits, "
        );
        let run = match self.member.harness == CLAUDE {
            true => format!("{BROUGHT}: {act}. {wait}run it again."),
            false => format!(
                "{wait}run `{co} msg inbox`, {act}, then run `{co} msg wait` again."
            ),
        };
        (
            run,
            "stay idle: the wait costs nothing, and the watcher wakes you if your session is down.".to_owned(),
        )
    }
}
