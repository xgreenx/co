//! `page.gripes`: what cost the members time and what becomes of each.

use std::{
    fs,
    slice,
    sync::Arc,
};

use co_core::{
    Build,
    Config,
    daemon::Serves as _,
};
use co_ledger::{
    Signature,
    gripes::{
        End,
        Gripes,
        Mend,
        Minutes,
        Named,
        Naming,
        Which,
    },
};
use co_page::gripes::{
    GripeList,
    Griped,
};
use co_store::store::StoreError;

use crate::{
    Company,
    MEMBERS,
    Outcome,
    TASKS,
};

const PLAN: &str = "| row | owner | state |\n|---|---|---|\n| Printer | dev-1 | open |\n| Paper | dev-1 | done |\n";

/// A gripe of the sample.
struct Met {
    text: &'static str,
    /// Who named it, each with the minutes it cost them; 0 where they didn't say.
    by: &'static [(&'static str, u32)],
    end: Option<End>,
}

/// Five gripes, one of each that may become of it, the dearest first.
pub(crate) fn sample() -> Outcome<Griped> {
    let company = Company::of(&MEMBERS)?;
    company.open(&TASKS[0], 0)?;
    fs::write(company.tasks().join(TASKS[0].id).join("plan.md"), PLAN)?;
    let mends = |row: &str| -> Outcome<End> {
        Ok(End::Subtask {
            subtask: format!("{}/{row}", TASKS[0].id).parse()?,
        })
    };
    let no = End::No {
        reason: "The till is due for a new one in June.".to_owned(),
    };
    let met = [
        Met {
            text: "Labels are typed twice, once for the till and once for the shelf",
            by: &[("dev-1", 50), ("dev-2", 25), ("rev-1", 10)],
            end: None,
        },
        Met {
            text: "The label printer stops after ten labels",
            by: &[("dev-1", 40), ("dev-2", 0)],
            end: Some(mends("Printer")?),
        },
        Met {
            text: "The paper for the labels ran out on a Saturday",
            by: &[("dev-2", 30)],
            end: Some(mends("Paper")?),
        },
        Met {
            text: "Two members count the same shelf",
            by: &[("rev-1", 15)],
            end: Some(End::Decision {
                decision: "P-0002".parse()?,
            }),
        },
        Met {
            text: "The till is slow in the morning",
            by: &[("dev-1", 0)],
            end: Some(no),
        },
    ];
    let store = company.store();
    let approvals = Config::load(&Build::compiled())?.approvals;
    for Met { text, by, end } in met {
        let mut which = Which::New;
        for (nth, (by, minutes)) in by.iter().enumerate() {
            let known = Gripes::of(&**store.reading())?;
            let naming = Naming {
                at: format!("2026-05-0{}T09:00:00+00:00", nth + 1).parse()?,
                by: (*by).to_owned(),
                row: None,
                text: text.to_owned(),
                minutes: Some(Minutes(*minutes)).filter(|minutes| minutes.0 > 0),
                counts: None,
            };
            let Named::Recorded { gripe, line } =
                known.name(which, naming, &approvals, |_| Ok(Mend::Waits))?
            else {
                return Err("a gripe is not said to be a new one".into());
            };
            store.write::<_, StoreError>(|write| {
                write.add_rows(slice::from_ref(&line), "gripe")
            })?;
            which = Which::Same(gripe.id);
        }
        if let (Which::Same(id), Some(end)) = (which, end) {
            let signature = Signature {
                by: "lead-1",
                at: "2026-05-04T09:00:00+00:00".parse()?,
            };
            let (_, line) =
                Gripes::of(&**store.reading())?.end(id, end, signature, &approvals)?;
            store.write::<_, StoreError>(|write| {
                write.add_rows(slice::from_ref(&line), "gripe ended")
            })?;
        }
    }
    let route = GripeList {
        store: Arc::clone(store.reading()),
        staff: company.staff(),
        screens: company.screens(),
    };
    Ok(route.serve(())?)
}
