//! Values that are stored under a check, and the setters that change later what the check read.

use std::collections::BTreeSet;

use crate::{
    NoPart,
    contracts::code::Limits,
};

use super::{
    code::{
        Code,
        Deployed,
    },
    tree::{
        Function,
        FunctionKind,
        Id,
        Place,
    },
    walk::{
        Check,
        Field,
        Origin,
        Picked as _,
        Seen,
    },
};

/// The modifiers of a function that runs once, before anything is set.
const ONCE: [&str; 2] = ["initializer", "reinitializer"];

/// A setter that changes what another function checked before it stored something.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Loosened<'t> {
    /// The setter's place.
    pub(crate) setter_at: Place,
    /// The check's.
    pub(crate) check_at: Place,
    /// The setter.
    pub(crate) setter: &'t str,
    /// The field that it changes.
    pub(crate) changes: String,
    /// The function with the check.
    pub(crate) checker: &'t str,
    /// The fields that it stores under the check.
    pub(crate) stores: String,
}

impl Function {
    /// Whether somebody can call it again and again to change what is stored.
    fn sets(&self, code: &Code<'_>) -> bool {
        let once = self.modifiers.iter().any(|modifier| {
            let id = modifier.modifier_name.referenced_declaration;
            code.function(id)
                .is_some_and(|modifier| ONCE.contains(&modifier.name.as_str()))
        });
        self.changes() && !once && self.kind != Some(FunctionKind::Constructor)
    }
}

impl Seen {
    /// The fields that say who may make the call.
    fn callers(&self) -> BTreeSet<&[Id]> {
        let checks = self.checks.iter();
        checks
            .filter(|check| check.on.contains(&Origin::Caller))
            .flat_map(|check| check.on.fields())
            .map(|field| field.path.as_slice())
            .collect()
    }

    /// The fields that it stores from what `check` looks at.
    fn under(&self, check: &Check) -> Vec<&Field> {
        let inputs = check.on.inputs();
        let writes = self.writes.iter();
        writes
            .filter(|write| !write.by.inputs().is_disjoint(&inputs))
            .map(|write| &write.field)
            .collect()
    }

    fn writes(&self, field: &Field) -> bool {
        self.writes.iter().any(|write| write.field.overlaps(field))
    }

    /// Whether a check of it looks at one of `fields`.
    fn looks_at(&self, fields: &[&Field]) -> bool {
        let mut looked = self.checks.iter().flat_map(|check| check.on.fields());
        looked.any(|looked| fields.iter().any(|field| field.overlaps(looked)))
    }
}

impl<'t> Loosened<'t> {
    /// Those among `calls`, what each entry of `contract` does.
    pub(crate) fn among(
        code: &Code<'t>,
        contract: &Deployed<'t>,
        calls: &[Seen],
        limits: &Limits<'_>,
    ) -> Result<BTreeSet<Loosened<'t>>, NoPart> {
        let entries = contract.entries.iter().copied().zip(calls);
        let setters = Setters {
            code,
            limits,
            all: entries.filter(|(entry, _)| entry.sets(code)).collect(),
        };
        let mut loosened = BTreeSet::new();
        for checker in &setters.all {
            let checks = checker.1.checks.iter();
            for check in checks.filter(|check| !check.on.contains(&Origin::Caller)) {
                loosened.extend(setters.loosen(*checker, check)?);
            }
        }
        Ok(loosened)
    }
}

/// The entries of a contract that set what it stores, each with what it does.
struct Setters<'c, 't> {
    code: &'c Code<'t>,
    limits: &'c Limits<'c>,
    all: Vec<(&'t Function, &'c Seen)>,
}

impl<'t> Setters<'_, 't> {
    /// Those that change what `check` of `checker` looks at, and don't look at what it stores.
    fn loosen(
        &self,
        (checker, call): (&'t Function, &Seen),
        check: &Check,
    ) -> Result<Vec<Loosened<'t>>, NoPart> {
        let mut loosened = Vec::new();
        let stores = call.under(check);
        let Some(check_at) = check.at.filter(|_| !stores.is_empty()) else {
            return Ok(loosened);
        };
        for field in check.on.fields().filter(|field| !call.writes(field)) {
            self.limits.hold(0)?;
            let others = self.all.iter().filter(|(setter, other)| {
                setter.id != checker.id
                    && other.writes(field)
                    && other.callers() == call.callers()
                    && !other.looks_at(&stores)
            });
            loosened.extend(others.map(|(setter, _)| Loosened {
                setter_at: setter.src,
                check_at,
                setter: setter.called(),
                changes: self.code.named([field]),
                checker: checker.called(),
                stores: self.code.named(stores.iter().copied()),
            }));
        }
        Ok(loosened)
    }
}

impl Code<'_> {
    /// The names of `fields`, each once: "`fee` and `share.rate`".
    pub(crate) fn named<'f>(
        &self,
        fields: impl IntoIterator<Item = &'f Field>,
    ) -> String {
        let names: BTreeSet<String> = fields
            .into_iter()
            .map(|field| {
                let path = field.path.iter().filter_map(|id| self.field(*id));
                format!("`{}`", path.collect::<Vec<_>>().join("."))
            })
            .collect();
        names.into_iter().collect::<Vec<_>>().join(" and ")
    }
}
