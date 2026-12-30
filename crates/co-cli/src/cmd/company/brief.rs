//! How the pull requests stand that a member just read of or acted on, by what the daemon keeps of them, so that no call asks
//! for it.

use std::time::Duration;

use co_core::{
    Beginning as _,
    OneLine as _,
    PullRequestRef,
    Sha,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_review::state::{
    Brief,
    BriefsRoute,
};

use crate::{
    Context,
    cmd::msg::Print as _,
};

/// The most requests that are told: a message that names more is a list, which its reader does not go through.
const MOST: usize = 5;
/// How long the end of an act waits for the daemon.
const SHORTLY: Duration = Duration::from_secs(2);
/// The most characters of a line: `co pr state` has the rest.
const LINE: usize = 600;
/// What precedes the lines.
const HEADING: &str = "The requests named here as they stand now, so ask for none of it; `co pr state <link>` has the rest of \
                       a line that ends with `…`:";

/// Pull requests that a text names, each once, in its order.
#[derive(Debug, Default)]
pub(crate) struct Named(Vec<PullRequestRef>);

impl Named {
    /// Those that `texts` link, the first [`MOST`].
    pub(crate) fn of<'t>(texts: impl IntoIterator<Item = &'t str>) -> Named {
        let mut named = Vec::new();
        for pr in texts.into_iter().flat_map(PullRequestRef::linked) {
            if named.len() == MOST {
                break;
            }
            if !named.contains(&pr) {
                named.push(pr);
            }
        }
        Named(named)
    }

    /// Whether it names none.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How they stand, a line each, as `daemon` tells it within `deadline`; none where it keeps none of them.
    pub(crate) fn stand(
        &self,
        daemon: &dyn Daemon,
        deadline: Duration,
    ) -> Result<Option<String>, Unanswered> {
        let briefs = ask::<BriefsRoute>(daemon, &self.0, deadline)?;
        let lines = briefs.iter().map(|brief| {
            format!("\n- {}", brief.to_string().one_line().first_words(LINE))
        });
        let lines: String = lines.collect();
        Ok((!lines.is_empty()).then(|| format!("{HEADING}{lines}")))
    }
}

impl Context<'_> {
    /// Prints how `pr` stands at `head`, for whoever just acted on it: whom it waits for is told by the act. Nothing where the
    /// daemon still tells of another head, or of the draft that it was. The act went through, so what fails here is only logged.
    pub(crate) fn tells_brief(&mut self, pr: &PullRequestRef, head: &Sha) {
        let asked = vec![pr.clone()];
        let daemon = self.company.daemon();
        let briefs =
            daemon.and_then(|daemon| Ok(ask::<BriefsRoute>(daemon, &asked, SHORTLY)?));
        let briefs = briefs.unwrap_or_else(|why| {
            tracing::warn!(%pr, %why, "co_cli::cmd::company::brief: how the request stands is not told");
            Vec::new()
        });
        let now = briefs
            .into_iter()
            .find(|brief| brief.head == *head && !brief.draft);
        let Some(brief) = now else {
            return;
        };
        let brief = Brief {
            next: None,
            ..brief
        };
        if let Err(why) = self.out.print(format_args!("now: {brief}\n")) {
            tracing::warn!(%pr, %why, "co_cli::cmd::company::brief: how the request stands is not printed");
        }
    }
}
