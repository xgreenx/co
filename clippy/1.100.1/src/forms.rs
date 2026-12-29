//! How serde stores a value of a type, as far as the type tells.

use co_facts::StoredAs;
use rustc_hir::def_id::LocalDefId;
use rustc_middle::ty::{
    self,
    Ty,
    TyCtxt,
};

use crate::facts::Reads as _;

/// The forms of a crate's types.
pub(crate) trait Forms<'tcx> {
    /// How a value of type `of` is stored.
    fn shape(self, of: Ty<'tcx>) -> StoredAs;

    /// What the type `id` is read as, which an attribute calls `named`.
    fn read_as(self, id: LocalDefId, named: &str) -> StoredAs;

    /// What the type `id` is written as, which an attribute calls `named`.
    fn written_as(self, id: LocalDefId, named: &str) -> StoredAs;

    /// The types that an `impl` of this crate makes of the type `id`, or it of them where it `is_made`.
    fn turned(self, id: LocalDefId, is_made: bool) -> Vec<Ty<'tcx>>;

    /// The one of `all` that the code calls `named`; without one of that name the only one, which has another name there.
    fn called(self, all: &[Ty<'tcx>], named: &str) -> StoredAs;
}

impl<'tcx> Forms<'tcx> for TyCtxt<'tcx> {
    fn shape(self, of: Ty<'tcx>) -> StoredAs {
        let boxed = |of: Ty<'tcx>| Box::new(self.shape(of));
        match of.kind() {
            ty::Bool => StoredAs::Truth,
            ty::Int(_) | ty::Uint(_) | ty::Float(_) => StoredAs::Number(of.to_string()),
            ty::Str => StoredAs::Text,
            ty::Ref(_, inner, _) => self.shape(*inner),
            ty::Array(part, _) | ty::Slice(part) => StoredAs::List(boxed(*part)),
            ty::Tuple(parts) => {
                StoredAs::Row(parts.iter().map(|part| self.shape(part)).collect())
            }
            ty::Adt(adt, args) => {
                let own = || StoredAs::Own {
                    path: self.path_of(adt.did()),
                    of: args
                        .iter()
                        .map(|given| match given.as_type() {
                            Some(of) => self.shape(of),
                            // Its place counts among the parameters.
                            None => StoredAs::Other(given.to_string()),
                        })
                        .collect(),
                };
                let from = self.crate_name(adt.did().krate);
                if !self.is_standard(adt.did()) && from.as_str() != "indexmap" {
                    return own();
                }
                let types: Vec<Ty<'tcx>> = args.types().collect();
                match (self.item_name(adt.did()).as_str(), types.as_slice()) {
                    ("String" | "PathBuf" | "Path", _) => StoredAs::Text,
                    ("Option", [of, ..]) => StoredAs::Maybe(boxed(*of)),
                    (
                        "Arc" | "Box" | "Cell" | "Cow" | "Mutex" | "NonZero" | "Rc"
                        | "RefCell" | "Reverse" | "RwLock" | "Saturating" | "Wrapping",
                        [of, ..],
                    ) => self.shape(*of),
                    (
                        "BTreeSet" | "BinaryHeap" | "HashSet" | "IndexSet" | "LinkedList"
                        | "Vec" | "VecDeque",
                        [of, ..],
                    ) => StoredAs::List(boxed(*of)),
                    ("BTreeMap" | "HashMap" | "IndexMap", [key, of, ..]) => {
                        StoredAs::Map(boxed(*key), boxed(*of))
                    }
                    _ => own(),
                }
            }
            ty::Param(given) => StoredAs::Given(given.index),
            _ => StoredAs::Other(of.to_string()),
        }
    }

    fn read_as(self, id: LocalDefId, named: &str) -> StoredAs {
        self.called(&self.turned(id, true), named)
    }

    fn written_as(self, id: LocalDefId, named: &str) -> StoredAs {
        self.called(&self.turned(id, false), named)
    }

    fn turned(self, id: LocalDefId, is_made: bool) -> Vec<Ty<'tcx>> {
        let is_it = |of: Ty<'tcx>| {
            of.ty_adt_def()
                .is_some_and(|adt| adt.did() == id.to_def_id())
        };
        let mut turned = Vec::new();
        for (implemented, impls) in self.all_local_trait_impls(()) {
            if !self.is_standard(*implemented) {
                continue;
            }
            // Whether the type that has the `impl` is the one that is made.
            let makes_own = match self.item_name(*implemented).as_str() {
                "From" | "TryFrom" => true,
                "Into" => false,
                _ => continue,
            };
            for one in impls {
                let of = self
                    .impl_trait_ref(*one)
                    .instantiate_identity()
                    .skip_norm_wip();
                let (own, other) = (of.args.type_at(0), of.args.type_at(1));
                let (it, with) = match makes_own == is_made {
                    true => (own, other),
                    false => (other, own),
                };
                if is_it(it) {
                    turned.push(with);
                }
            }
        }
        turned
    }

    fn called(self, all: &[Ty<'tcx>], named: &str) -> StoredAs {
        let last = |path: &str| {
            let bare = path.split('<').next().unwrap_or(path).trim();
            bare.rsplit("::").next().unwrap_or(bare).to_owned()
        };
        let named = last(named);
        let of = all.iter().find(|of| last(&of.to_string()) == named);
        match (of, all) {
            (Some(of), _) | (None, [of]) => self.shape(*of),
            (None, _) => StoredAs::Other(named),
        }
    }
}
