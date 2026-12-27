//! The lints that need to see one crate alone: free functions that belong on a type, and the types that serde stores.

use std::collections::BTreeSet;

use clippy_utils::is_in_test;
use co_facts::{
    Find,
    Stored,
    StoredField,
};
use rustc_ast::tokenstream::{
    TokenStream,
    TokenTree,
};
use rustc_attr_ir::{
    AttrArgs,
    lang_items::LangItem,
};
use rustc_hir::{
    Attribute,
    HirId,
    PatKind,
    def::DefKind,
    def_id::{
        DefId,
        LocalDefId,
    },
};
use rustc_middle::ty::{
    self,
    Ty,
    TyCtxt,
};
use rustc_span::Span;

use crate::{
    facts::Reads as _,
    written::Written,
};

/// The types of the standard library and of common crates that hold plain data: a text, a number, a list, a moment.
const PLAIN: [&str; 50] = [
    "Address",
    "B256",
    "BTreeMap",
    "BTreeSet",
    "BinaryHeap",
    "Bytes",
    "CStr",
    "CString",
    "Cow",
    "Date",
    "DateTime",
    "Duration",
    "FixedBytes",
    "HashMap",
    "HashSet",
    "I256",
    "IndexMap",
    "IndexSet",
    "Instant",
    "IpAddr",
    "Ipv4Addr",
    "Ipv6Addr",
    "NaiveDate",
    "NaiveDateTime",
    "NonZeroU32",
    "NonZeroU64",
    "NonZeroUsize",
    "OffsetDateTime",
    "Ordering",
    "OsStr",
    "OsString",
    "Path",
    "PathBuf",
    "Pubkey",
    "Range",
    "RangeInclusive",
    "Result",
    "SignedDuration",
    "SocketAddr",
    "String",
    "SystemTime",
    "Timestamp",
    "TokenStream",
    "U256",
    "Uri",
    "Url",
    "Uuid",
    "Vec",
    "VecDeque",
    "Zoned",
];
/// The same where a type of ours may have the name too: these count with their crate.
const PLAIN_OF: [(&str, &str); 3] =
    [("serde_json", "Value"), ("toml", "Map"), ("toml", "Value")];
/// What holds one value of another type, which is what the function takes.
const AROUND: [&str; 8] = [
    "Arc",
    "Box",
    "MutexGuard",
    "Option",
    "Pin",
    "Rc",
    "RwLockReadGuard",
    "RwLockWriteGuard",
];

/// What the lints find in one crate.
pub(crate) trait Lints<'tcx> {
    /// The free functions that belong on the type of their first parameter, but for those that `written` tells a macro or
    /// a framework wants free.
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Find)>;

    /// The types of its program that serde writes and reads.
    fn stored(self) -> Vec<Stored>;
}

impl<'tcx> Lints<'tcx> for TyCtxt<'tcx> {
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Find)> {
        let functions = self.hir_crate_items(()).definitions();
        let functions = functions.filter(|id| {
            self.def_kind(*id) == DefKind::Fn && !self.def_span(*id).from_expansion()
        });
        let finds = functions.filter_map(|id| {
            let on = self.belongs_on(id)?;
            let name = self.item_name(id);
            let span = self.item_ident(id).span;
            let (file, line, _) = self.lines(span);
            let place = (file, line);
            if written.handed.contains(&place) || written.named.contains(name.as_str()) {
                return None;
            }
            let (file, line) = place;
            let find = Find {
                file,
                line,
                lint: "free-function".to_owned(),
                key: format!("fn {name}"),
                says: format!(
                    "fn {name} belongs on {on}: make it a method, or a trait's where the type is another crate's"
                ),
            };
            Some((span, find))
        });
        finds.collect()
    }

    fn stored(self) -> Vec<Stored> {
        let types = self.hir_crate_items(()).definitions();
        let types = types.filter(|id| {
            matches!(self.def_kind(*id), DefKind::Struct | DefKind::Enum)
                && self.is_stored(*id)
        });
        types.map(|id| self.stored_form(id)).collect()
    }
}

/// An object that a function takes.
struct Taken {
    /// The type's name.
    name: String,
    /// Whether the function borrows it.
    lent: bool,
}

/// What a function takes and gives.
trait Takes<'tcx> {
    /// The type that the free function `id` belongs on; none where it is right as it is.
    fn belongs_on(self, id: LocalDefId) -> Option<String>;

    /// The object that a parameter of type `of` is; none for plain data, for a list, and for what a trait stands for.
    fn taken(self, of: Ty<'tcx>) -> Option<Taken>;

    /// Whether a value of type `of` is, or holds, something other than plain data.
    fn makes(self, of: Ty<'tcx>) -> bool;

    /// Whether `id` is a type of plain data.
    fn is_plain(self, id: DefId) -> bool;
}

impl<'tcx> Takes<'tcx> for TyCtxt<'tcx> {
    fn belongs_on(self, id: LocalDefId) -> Option<String> {
        // An extractor taken apart is a web framework's handler, and an unnamed parameter answers a signature that another
        // function asks for.
        let first = self.hir_maybe_body_owned_by(id)?.params.first()?;
        if !matches!(first.pat.kind, PatKind::Binding(..)) {
            return None;
        }
        let signature = self
            .fn_sig(id)
            .instantiate_identity()
            .skip_norm_wip()
            .skip_binder();
        let taken = self.taken(*signature.inputs().first()?)?;
        let output = match self.asyncness(id).is_async() {
            true => self.get_impl_future_output_ty(signature.output())?,
            false => signature.output(),
        };
        // One that takes a value and gives another makes it from the first.
        (taken.lent || !self.makes(output)).then_some(taken.name)
    }

    fn taken(self, of: Ty<'tcx>) -> Option<Taken> {
        match of.kind() {
            ty::Ref(_, inner, _) => self.taken(*inner).map(|taken| Taken {
                lent: true,
                ..taken
            }),
            ty::Adt(adt, args) => {
                let name = self.item_name(adt.did());
                match AROUND.contains(&name.as_str()) && !adt.did().is_local() {
                    true => self.taken(args.types().next()?),
                    false => (!self.is_plain(adt.did())).then(|| Taken {
                        name: name.to_string(),
                        lent: false,
                    }),
                }
            }
            _ => None,
        }
    }

    fn makes(self, of: Ty<'tcx>) -> bool {
        match of.kind() {
            ty::Tuple(parts) => parts.iter().any(|part| self.makes(part)),
            ty::Array(part, _) => self.makes(*part),
            ty::Dynamic(..) => true,
            ty::Alias(..) => true,
            ty::Adt(_, args) => {
                self.taken(of).is_some()
                    || args.types().next().is_some_and(|part| self.makes(part))
            }
            _ => false,
        }
    }

    fn is_plain(self, id: DefId) -> bool {
        let (of, name) = (self.crate_name(id.krate), self.item_name(id));
        !id.is_local()
            && (PLAIN.contains(&name.as_str())
                || PLAIN_OF
                    .iter()
                    .any(|(from, plain)| of.as_str() == *from && name.as_str() == *plain))
    }
}

/// How serde stores a type.
trait Stores {
    /// Whether the type `id` is written and read by serde's derives, and serves more than tests.
    fn is_stored(self, id: LocalDefId) -> bool;

    /// The form of the type `id`.
    fn stored_form(self, id: LocalDefId) -> Stored;

    /// The bare words in the attributes of `id` that serde reads.
    fn serde_words(self, id: HirId) -> BTreeSet<String>;
}

impl Stores for TyCtxt<'_> {
    fn is_stored(self, id: LocalDefId) -> bool {
        let derived = self.derived_by(id);
        let derives = |wanted: &str| {
            let mut of = derived
                .iter()
                .map(|of| (self.crate_name(of.krate), self.item_name(*of)));
            of.any(|(from, name)| {
                from.as_str().starts_with("serde") && name.as_str() == wanted
            })
        };
        derives("Serialize")
            && derives("Deserialize")
            && !is_in_test(self, self.local_def_id_to_hir_id(id))
    }

    fn stored_form(self, id: LocalDefId) -> Stored {
        let whole = self.serde_words(self.local_def_id_to_hir_id(id));
        let is_enum = self.def_kind(id) == DefKind::Enum;
        let mut form = Stored {
            file: self.lines(self.def_span(id)).0,
            path: self.path_of(id.to_def_id()),
            strict: whole.contains("deny_unknown_fields"),
            takes_any_kind: false,
            fields: Vec::new(),
            kinds: Vec::new(),
        };
        for variant in self.adt_def(id).variants() {
            let kind = is_enum.then(|| variant.name.to_string());
            if let (Some(kind), Some(own)) = (&kind, variant.def_id.as_local()) {
                let words = self.serde_words(self.local_def_id_to_hir_id(own));
                if words.contains("skip") {
                    continue;
                }
                form.takes_any_kind |= words.contains("other");
                form.kinds
                    .push((kind.clone(), self.lines(variant.ident(self).span).1));
            }
            for field in &variant.fields {
                let Some(own) = field.did.as_local() else {
                    continue;
                };
                let words = self.serde_words(self.local_def_id_to_hir_id(own));
                if words.contains("skip") {
                    continue;
                }
                let has = |names: &[&str]| names.iter().any(|name| words.contains(*name));
                let of = self
                    .type_of(field.did)
                    .instantiate_identity()
                    .skip_norm_wip();
                let is_option = of
                    .ty_adt_def()
                    .is_some_and(|of| self.is_lang_item(of.did(), LangItem::Option));
                // A reader of its own is called for a value that is there alone.
                let may_lack = is_option && !has(&["with", "deserialize_with"]);
                let spared = has(&["default", "flatten", "skip_deserializing"])
                    || !is_enum && whole.contains("default");
                form.fields.push(StoredField {
                    name: field.name.to_string(),
                    kind: kind.clone(),
                    line: self.lines(self.type_span(own)).1,
                    required: !spared && !may_lack,
                });
            }
        }
        form
    }

    fn serde_words(self, id: HirId) -> BTreeSet<String> {
        let mut words = BTreeSet::new();
        for attribute in self.hir_attrs(id) {
            if let Attribute::Unparsed(written) = attribute
                && written
                    .path
                    .segments
                    .first()
                    .is_some_and(|first| first.as_str() == "serde")
                && let AttrArgs::Delimited(args) = &written.args
            {
                args.tokens.gather(&mut words);
            }
        }
        words
    }
}

/// Reads the bare words of an attribute.
trait Gathers {
    /// Adds them to `words`.
    fn gather(&self, words: &mut BTreeSet<String>);
}

impl Gathers for TokenStream {
    fn gather(&self, words: &mut BTreeSet<String>) {
        for token in self.iter() {
            match token {
                TokenTree::Token(token, _) => {
                    words.extend(token.ident().map(|(word, _)| word.to_string()))
                }
                TokenTree::Delimited(_, _, _, inner) => inner.gather(words),
            }
        }
    }
}
