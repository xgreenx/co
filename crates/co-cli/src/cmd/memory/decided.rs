//! The judging of a decision that the daemon begins by itself: a plain call to a model, and its yes as a waiting note.

use co_core::{
    At,
    DecisionId,
    OneLine as _,
    Refusal,
    System,
    SystemClock,
    WATCHER,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        EndedFeature,
        Hold,
        Judged,
        Ledger,
        Level,
        Moment,
        Reach,
        Reader,
    },
    notes::{
        Form,
        JUDGE,
        Needed,
        Notes,
        Source,
        Topic,
        Without,
    },
};
use co_reader::{
    AskedFeature,
    Decided,
    DecidedToml,
    Draft,
    Opened,
    PlainCall,
    ReadError,
    ReaderToml,
    Reuse,
};
use co_roles::roles::Catalog;
use co_store::{
    roster::Session,
    stamp::UtcDay as _,
    store::{
        Store,
        StoreError,
    },
    task::Tasks,
};
use co_usage::{
    JobSpend,
    Tokens,
};
use co_watch::{
    decided::JudgesDecisions,
    unjudged::Reading,
};
use jiff::{
    Timestamp,
    civil::Date,
};

use super::{
    own::OwnReader,
    propose::{
        Reads,
        ToldLines,
    },
};
use crate::Company;

/// How many of the decisions that one names the model is shown.
const NAMED: usize = 4;

/// What a judgement goes by.
struct Judging<'j, 'c> {
    company: &'j Company<'c>,
    store: &'j Store,
    config: &'j ReaderToml,
    /// The most it may cost.
    dollars: f64,
    today: Date,
}

/// Why a decision has no judgement.
struct Unanswered {
    why: String,
    /// Whether no other can be judged for now either.
    stops_all: bool,
    /// What it cost; none where claude never said.
    dollars: Option<f64>,
}

/// How a decision that is to be judged reads.
#[derive(PartialEq, Eq)]
struct Stands {
    /// The line that says last for whom it holds or names a feature for the first time.
    line: u64,
    /// What became of each feature it asks for.
    features: Vec<EndedFeature>,
    /// Whether it holds, or why it is over.
    hold: Hold,
    /// The owner's words, without what was marked as a closed task's.
    words: String,
}

impl Stands {
    /// The decision `id` of `ledger` at `moment`; none where it is not to be judged.
    fn of(
        ledger: &Ledger,
        id: DecisionId,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<Option<Stands>, StoreError> {
        let due = ledger.to_judge(ledger.recorded(id), moment)?.pop();
        Ok(due.map(|due| Stands {
            line: due.line,
            features: due.features,
            hold: ledger.hold(due.decision, moment),
            words: due.decision.words.clone(),
        }))
    }
}

impl From<Refusal> for Unanswered {
    /// What stops before the call costs nothing.
    fn from(why: Refusal) -> Unanswered {
        Unanswered {
            why: why.to_string(),
            stops_all: false,
            dollars: Some(0.0),
        }
    }
}

impl Judging<'_, '_> {
    /// What the model is shown of `decision` as it `stands`, nothing of a closed task among it.
    fn shown(
        &self,
        ledger: &Ledger,
        (decision, stands): (&Decision, &Stands),
    ) -> Result<Decided, Refusal> {
        let build = self.company.build();
        let closed = build.closed_tasks()?;
        let anybody = Reader::anybody(closed.clone());
        let words = ledger.words(decision, &anybody);
        let catalog =
            Catalog::load(build).map_err(|e| Refusal::new(format!("the roles: {e}")))?;
        let approvals = &self.company.config()?.approvals;
        // None of these was looked through as the decision was chosen.
        let open = |text: &String| {
            anybody.reads(text, &[]).is_ok() && approvals.note_secret(text).is_none()
        };
        let over = match &stands.hold {
            Hold::Over(why) => {
                let why = Some(why.to_string()).filter(open);
                Some(why.unwrap_or_else(|| "ended by hand".to_owned()))
            }
            Hold::Holds | Hold::Unsorted => None,
        };
        let said = format!("{} {words}", decision.settles);
        let mut named: Vec<DecisionId> = Vec::new();
        for word in said.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
            if let Ok(id) = word.parse()
                && id != decision.id
                && !named.contains(&id)
            {
                named.push(id);
            }
        }
        let named = named.into_iter().filter_map(|id| ledger.recorded(id));
        let named = named.filter(|other| {
            let task = other.task.as_deref().unwrap_or_default();
            let texts = [&*other.settles, task];
            other.kept_by(&closed).is_none()
                && texts.iter().all(|text| closed.named(text).is_none())
        });
        let told = ToldLines::of(build, catalog.roles.values().map(Reads::from))
            .with_skills(build, self.company.home()?);
        let title = decision.task.as_deref().map(|task| self.store.shared(task));
        let title = title
            .and_then(Result::ok)
            .map(|task| task.title.clone())
            .filter(open);
        Ok(Decided {
            words,
            settles: decision.settles.clone(),
            asked: anybody.question(decision).and_then(Result::ok),
            task: title,
            holds_for: decision
                .reach
                .as_ref()
                .map(|reach| reach.level().to_string()),
            holds_until: decision
                .reach
                .as_ref()
                .map(|reach| reach.ends().to_string())
                .filter(open),
            over,
            features: stands
                .features
                .iter()
                .map(|feature| AskedFeature {
                    // What a closed task is to do stays with its members, whether or not it names the task.
                    says: feature
                        .says
                        .clone()
                        .filter(|says| open(says) && open(&feature.task)),
                    built: feature.built,
                })
                .collect(),
            named: named
                .take(NAMED)
                .map(|other| Opened {
                    place: other.id.to_string(),
                    text: other.settles.clone(),
                })
                .collect(),
            told: told
                .nearest(&decision.settles, &[])
                .lines()
                .map(|line| Opened {
                    place: line.place.clone(),
                    text: line.text.clone(),
                })
                .collect(),
            roles: catalog.roles.into_keys().collect(),
            repositories: self.config.repositories().map(str::to_owned).collect(),
        })
    }

    /// What the model says of `decided`, its price counted by `co usage`.
    fn asked(&self, decided: &Decided) -> Result<(Reuse, f64), Unanswered> {
        let home = self.company.home()?;
        let call = PlainCall {
            runner: &System::default(),
            program: home.claude(),
            model: &self.config.model,
            dollars: self.dollars,
            env: self.company.env().clone(),
            folder: home.path().to_owned(),
        };
        let judged = call.judge(decided);
        let spent: Option<&Tokens> = match &judged {
            Ok((_, spent)) => Some(spent),
            Err(error) => error.spent(),
        };
        if let Some(tokens) = spent {
            let job = JobSpend {
                at: self.company.now(),
                model: self.config.model.clone(),
                tokens: tokens.clone(),
                searches: 0,
            };
            if let Err(error) = self.company.add_job(&job) {
                tracing::warn!(%error, "`co usage` does not count the judging of a decision");
            }
        }
        match judged {
            Ok((reuse, spent)) => Ok((reuse, spent.usd)),
            Err(error) => Err(Unanswered {
                why: error.to_string(),
                stops_all: ReadError::stops_all(&error),
                dollars: error.dollars(),
            }),
        }
    }

    /// Judges the decision `id` and writes down what it is: what the daemon's log says of it, and the price.
    fn run(&self, id: DecisionId) -> Result<(String, f64), Unanswered> {
        let gone = || Refusal::new(format!("{id} is not to be judged any more"));
        let ledger = Ledger::of(self.store).map_err(Refusal::from)?;
        let decision = ledger.recorded(id).ok_or_else(gone)?;
        let stands = Stands::of(&ledger, id, &Moment::at(self.store, self.today));
        let stands = stands.map_err(Refusal::from)?.ok_or_else(gone)?;
        let shown = self.shown(&ledger, (decision, &stands))?;
        let (reuse, dollars) = self.asked(&shown)?;
        let written = self.writes((decision, &stands), reuse);
        let said = written.map_err(|why| Unanswered {
            dollars: Some(dollars),
            ..why.into()
        })?;
        Ok((said, dollars))
    }

    /// Writes what `decision` is, as it `stood` at the call, with the note of a yes, and ends the note of a judgement before.
    /// None of it where the decision reads otherwise by now or is judged already: then it is judged as it reads, in its turn.
    fn writes(
        &self,
        (decision, stood): (&Decision, &Stands),
        reuse: Reuse,
    ) -> Result<String, Refusal> {
        let id = decision.id;
        let approvals = &self.company.config()?.approvals;
        let signature = Signature {
            by: JUDGE,
            at: At::from(self.company.now()),
        };
        let (form, why) = match reuse {
            Reuse::Yes(draft) => {
                let form = Judging::form(decision, draft)?.checked(approvals)?;
                (Some(form), "somebody can use it again".to_owned())
            }
            Reuse::No(why) => (None, why),
        };
        self.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let moment = Moment::at(&*write, self.today);
            if Stands::of(&ledger, id, &moment)?.as_ref() != Some(stood) {
                return Ok(format!(
                    "{id} changed while it was judged, so nothing is written"
                ));
            }
            let ended = Notes::legible(write)?.end_judged(
                id,
                &format!("{id} was judged anew"),
                signature,
                approvals,
            )?;
            write.add_rows(&ended, "notes a judgement touches")?;
            let note = match &form {
                Some(form) => {
                    let task = decision.task.clone();
                    let notes = Notes::of(write)?;
                    let (added, line) =
                        notes.add(form.clone(), JUDGE, task, signature.at)?;
                    write.add_rows(&[line], "note")?;
                    Some(added.note.id)
                }
                None => None,
            };
            let judged =
                ledger.judge(id, Judged { note, why: &why }, signature, approvals)?;
            write.add_rows(&[judged], "decision judged")?;
            Ok::<_, Refusal>(match note {
                Some(note) => format!("{id}: {note} waits for its reader"),
                None => format!("{id}: {why}"),
            })
        })
    }

    /// The note that `draft` makes of `decision`, for no other repository than the one it holds for.
    fn form(decision: &Decision, draft: Draft) -> Result<Form, Refusal> {
        let level = decision.reach.as_ref().map(Reach::level);
        let repositories = match level {
            Some(Level::Repository(repo)) => vec![repo.to_string()],
            _ => draft.repositories,
        };
        Ok(Form {
            text: draft.text.one_line().parse()?,
            needed: Needed::Topic(Topic::when(&draft.when.one_line())),
            program: None,
            without: Without::Said { id: decision.id },
            source: Source::Decision { id: decision.id },
            touches: Vec::new(),
            roles: draft.roles,
            repositories,
            learned_in: None,
        })
    }
}

impl JudgesDecisions for OwnReader {
    fn judge(&self, id: DecisionId, now: Timestamp) -> Reading {
        let config = match self.settings() {
            Ok(config) => config,
            Err(none) => return none,
        };
        let Some(DecidedToml { dollars, .. }) = config.decided else {
            return Reading::Off;
        };
        self.paid(&config, dollars, now, || {
            let seat = Session {
                id: WATCHER.to_owned(),
                claude: None,
            };
            let company = Company::new(&self.env, self.build.clone(), SystemClock)
                .in_chat(seat, "/".into());
            let judging = Judging {
                company: &company,
                store: &self.store,
                config: &config,
                dollars,
                today: now.utc_day(),
            };
            match judging.run(id) {
                Ok((said, dollars)) => (Reading::Done(said), Some(dollars)),
                Err(Unanswered {
                    why,
                    stops_all: true,
                    dollars,
                }) => (Reading::Stopped(why), dollars),
                Err(Unanswered { why, dollars, .. }) => (Reading::Failed(why), dollars),
            }
        })
    }
}
