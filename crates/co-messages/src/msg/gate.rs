//! `queue.gate`: a manager turns the ask gate on or off. Turning it on tells each member, once, which of its
//! asks were sent before the gate and stay out of its queue; the notice names their ids and senders, never their text.

use std::fmt;

use co_core::{
    At,
    MANAGER,
    Refusal,
    company::OWNER_WORD,
};
use co_store::called::called;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            MessageId,
            Sent,
            Wake,
        },
    },
    queue::{
        Gate,
        GateRoute,
        Gating,
        Listed,
    },
    send::Sending,
};

impl Answer<GateRoute> for Sending {
    /// Switches the gate for a manager, as the daemon knows the caller, never as the ask says; refused for anyone else
    /// and for a switch that changes nothing.
    fn answer(&self, asking: &Asking, gate: Gate) -> Result<Gating, Refusal> {
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let member = asking.member.as_str();
        if !directory.is_manager(member) {
            return Err(Refusal::new(format!(
                "the ask gate is a {}'s to switch",
                called(MANAGER)
            )));
        }
        let staged = |mailroom: &Mailroom| match gate {
            Gate::On => {
                let mut told = Vec::new();
                let mut notices = Vec::new();
                for ((to, asks), id) in
                    mailroom.queues().into_iter().zip(mailroom.next_ids())
                {
                    let older = OlderAsks {
                        since: at,
                        asks: asks
                            .iter()
                            .map(|ask| match ask.word() {
                                Some(_) => (ask.id, OWNER_WORD.to_owned()),
                                None => (ask.id, directory.label(&ask.sender).to_owned()),
                            })
                            .collect(),
                    };
                    told.push(Listed {
                        member: directory.label(to).to_owned(),
                        asks: asks.len(),
                    });
                    notices.push(older.notice(to, id));
                }
                Ok::<_, MailroomError>((mailroom.gating(member, at, notices)?, told))
            }
            Gate::Off => Ok((mailroom.ungating(member, at)?, Vec::new())),
        };
        let told = self.room.append(staged, |_, told| told).map_err(|e| {
            Refusal::new(format!("the ask gate did not switch: {}", e.flat()))
        })?;
        Ok(Gating { at, told })
    }
}

/// One member's asks sent before the gate, which stay out of its queue: each by its id and its sender's name.
struct OlderAsks {
    since: At,
    asks: Vec<(MessageId, String)>,
}

impl OlderAsks {
    /// The watcher's notice of them to `member`, logged as `id`; it rides with the member's next wake.
    fn notice(&self, member: &str, id: MessageId) -> Sent {
        WatcherNotice::to_member(member, self.to_string(), self.since, Wake::Ride)
            .sent(id)
    }
}

impl fmt::Display for OlderAsks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The ask gate stands from {}: an ask sent to you from now on keeps your turn from ending until you answer it \
             (`co msg send <sender> --re <id> --body-file -`), or, where it came to you by name, say only that you have it \
             (`co msg taken <id>`), hand it on (`co msg hand <id> <lead or manager> --body-file -`) or park it (`co msg park <id> --until \
             <M-…, PR link, time, or what a plan's row can wait for> --reason <why>`). These older \
             asks of yours stay out of your queue:",
            self.since
        )?;
        for (id, from) in &self.asks {
            write!(f, "\n- {id} from {}", called(from))?;
        }
        Ok(())
    }
}
