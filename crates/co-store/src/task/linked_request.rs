//! What a request of a task is of: a row's work, a repair of it, or its design.

use co_core::{
    ChangeName,
    DecisionId,
};

/// Whether a request holds the work of its rows or their design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// The rows' work. A repair of what merged is work of the same rows.
    Work {
        /// The merged request that it repairs.
        mends: Option<ChangeName>,
    },
    /// The rows' design, with none of their work in it. It stays one once no role of it is called any more.
    Design,
}

/// The kinds of request that a reader asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// Work and repairs.
    Work,
    /// Designs.
    Design,
    /// All of them.
    Any,
}

impl Of {
    fn holds(self, kind: &RequestKind) -> bool {
        match (self, kind) {
            (Of::Any, _)
            | (Of::Work, RequestKind::Work { .. })
            | (Of::Design, RequestKind::Design) => true,
            (Of::Work, RequestKind::Design) | (Of::Design, RequestKind::Work { .. }) => {
                false
            }
        }
    }
}

/// A request that a task links or joined, and the plan rows it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedRequest {
    kind: RequestKind,
    rows: Vec<String>,
    /// False once another member linked it and named no row yet.
    named: bool,
    /// Whether its files said what it is, which no tag then changes.
    read: bool,
    /// The owner's decision by which it is to merge.
    decision: Option<DecisionId>,
    /// Why a manager has the owner decide on its merge.
    handed: Option<String>,
}

impl Default for LinkedRequest {
    /// Work for no row yet.
    fn default() -> LinkedRequest {
        LinkedRequest {
            kind: RequestKind::Work { mends: None },
            rows: Vec::new(),
            named: false,
            read: false,
            decision: None,
            handed: None,
        }
    }
}

impl LinkedRequest {
    /// What it is.
    pub fn kind(&self) -> &RequestKind {
        &self.kind
    }

    /// The ids of the rows that it is for, in the order named, where it is one of those kinds; none where its link names
    /// no row.
    pub fn rows_of(&self, of: Of) -> &[String] {
        match self.named && of.holds(&self.kind) {
            true => &self.rows,
            false => &[],
        }
    }

    /// Whether it is a design.
    pub fn is_design(&self) -> bool {
        Of::Design.holds(&self.kind)
    }

    /// The ids of the rows that it was last for, whoever linked it.
    pub fn last_rows(&self) -> &[String] {
        &self.rows
    }

    /// The merged request that it mends.
    pub fn mends(&self) -> Option<&ChangeName> {
        match &self.kind {
            RequestKind::Work { mends } => mends.as_ref(),
            RequestKind::Design => None,
        }
    }

    /// The decision of the owner by which it is to merge, as it was last named.
    pub fn decision(&self) -> Option<DecisionId> {
        self.decision
    }

    /// It is to merge by `decision` from now on.
    pub(crate) fn decides(&mut self, decision: DecisionId) {
        self.decision = Some(decision);
    }

    /// Why a manager has the owner decide on its merge; none where they do not.
    pub fn handed(&self) -> Option<&str> {
        self.handed.as_deref()
    }

    /// The owner decides on its merge from now on, for the reason `why`; without one they no longer do.
    pub(crate) fn hands_up(&mut self, why: Option<String>) {
        self.handed = why;
    }

    /// It is for `rows` from now on, in place of any before.
    pub(crate) fn names(&mut self, rows: Vec<String>) {
        self.rows = rows;
        self.named = true;
    }

    /// Another member linked it, so it is for no row until its link names one. A design stays that of its rows.
    pub(crate) fn linked_anew(&mut self) {
        self.named = self.is_design();
    }

    /// Its work is none of `row`'s any more. A design stays that of its rows.
    pub(crate) fn leaves(&mut self, row: &str) {
        if !self.is_design() {
            self.rows.retain(|one| one != row);
        }
    }

    /// A tag calls a role to it as to a design: it is one unless its files said otherwise.
    pub(crate) fn becomes_design(&mut self) {
        if !self.read {
            self.names(self.rows_of(Of::Any).to_vec());
            self.kind = RequestKind::Design;
        }
    }

    /// Its files are a `design` and nothing else, or work.
    pub(crate) fn holds(&mut self, design: bool) {
        self.read = true;
        match design {
            true => {
                self.names(self.rows_of(Of::Any).to_vec());
                self.kind = RequestKind::Design;
            }
            false if self.is_design() => self.kind = RequestKind::Work { mends: None },
            false => (),
        }
    }

    /// It repairs `merged`. A design holds no work, so it repairs none.
    pub(crate) fn repairs(&mut self, merged: ChangeName) {
        if let RequestKind::Work { mends } = &mut self.kind {
            *mends = Some(merged);
        }
    }

    /// This change once `link`, a pull request recorded apart from it, shows it. Its own rows win, and those of the link
    /// stand where it names none.
    pub(crate) fn shown_by(self, link: LinkedRequest) -> LinkedRequest {
        let names = |one: &LinkedRequest| !one.rows_of(Of::Any).is_empty();
        let of_link = !names(&self) && (names(&link) || self.rows.is_empty());
        let read = self.read || link.read;
        let design = match (link.read, self.read) {
            (true, _) => link.is_design(),
            (false, true) => self.is_design(),
            (false, false) => self.is_design() || link.is_design(),
        };
        let kind = match design {
            true => RequestKind::Design,
            false => RequestKind::Work {
                mends: self.mends().or(link.mends()).cloned(),
            },
        };
        let (rows, named) = match of_link {
            true => (link.rows, link.named),
            false => (self.rows, self.named),
        };
        LinkedRequest {
            kind,
            rows,
            named,
            read,
            decision: link.decision.or(self.decision),
            handed: link.handed.or(self.handed),
        }
    }

    /// Whether its present link names its rows.
    pub(crate) fn is_named(&self) -> bool {
        self.named
    }
}
