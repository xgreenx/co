//! The lints that need to see one crate alone: free functions that belong on a type, and the types that serde stores.

use std::collections::BTreeSet;

use co_facts::{
    Find,
    SerdeCase,
    Stored,
    StoredField,
    StoredName,
};
use rustc_ast::{
    token::TokenKind,
    tokenstream::{
        TokenStream,
        TokenTree,
    },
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
            if written.handed.contains_key(&place) || written.named.contains(name.as_str()) {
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
    /// Whether the type `id` is written and read by serde's derives.
    fn is_stored(self, id: LocalDefId) -> bool;

    /// The form of the type `id`.
    fn stored_form(self, id: LocalDefId) -> Stored;

    /// What the attributes of `id` tell serde.
    fn serde(self, id: HirId) -> Serde;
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
        // One that is written as another type has that one's form.
        let words = self.serde(self.local_def_id_to_hir_id(id)).words;
        let is_another = ["from", "into", "remote", "try_from"]
            .iter()
            .any(|word| words.contains(*word));
        derives("Serialize") && derives("Deserialize") && !is_another
    }

    fn stored_form(self, id: LocalDefId) -> Stored {
        let whole = self.serde(self.local_def_id_to_hir_id(id));
        let is_enum = self.def_kind(id) == DefKind::Enum;
        let (file, line, _) = self.lines(self.def_span(id));
        let mut form = Stored {
            file,
            line,
            path: self.path_of(id.to_def_id()),
            strict: whole.words.contains("deny_unknown_fields"),
            takes_any_kind: whole.words.contains("untagged"),
            told_by: whole.told_by(),
            fields: Vec::new(),
            kinds: Vec::new(),
        };
        for variant in self.adt_def(id).variants() {
            let kind = is_enum.then(|| variant.name.to_string());
            let mut case = whole.case.clone();
            let mut of_kind = None;
            if let (Some(kind), Some(own)) = (kind, variant.def_id.as_local()) {
                let told = self.serde(self.local_def_id_to_hir_id(own));
                if told.words.contains("skip") {
                    continue;
                }
                form.takes_any_kind |= told.words.contains("other");
                let named = told.named(&kind, &whole.case, SerdeCase::variant);
                of_kind = Some(named.writes.clone());
                form.kinds.push(named);
                case = told.case.or(&whole.case_of_fields);
            }
            for field in &variant.fields {
                let Some(own) = field.did.as_local() else {
                    continue;
                };
                let told = self.serde(self.local_def_id_to_hir_id(own));
                if told.words.contains("skip") {
                    continue;
                }
                let has =
                    |names: &[&str]| names.iter().any(|name| told.words.contains(*name));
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
                    || !is_enum && whole.words.contains("default");
                let flat = has(&["flatten"]).then(|| of.to_string());
                form.fields.push(StoredField {
                    name: told.named(field.name.as_str(), &case, SerdeCase::field),
                    kind: of_kind.clone(),
                    line: self.lines(self.type_span(own)).1,
                    required: !spared && !may_lack,
                    flat,
                });
            }
        }
        form
    }

    fn serde(self, id: HirId) -> Serde {
        let mut told = Serde::default();
        for attribute in self.hir_attrs(id) {
            if let Attribute::Unparsed(written) = attribute
                && written
                    .path
                    .segments
                    .first()
                    .is_some_and(|first| first.as_str() == "serde")
                && let AttrArgs::Delimited(args) = &written.args
            {
                told.take_in(&args.tokens, None);
            }
        }
        told
    }
}

/// What the attributes of a type, a kind or a field tell serde.
#[derive(Default)]
struct Serde {
    /// The bare words.
    words: BTreeSet<String>,
    /// The name that `rename` gives.
    name: Sides,
    /// Those that `alias` gives.
    aliases: Vec<String>,
    /// The case that `rename_all` gives.
    case: Sides,
    /// The one that `rename_all_fields` gives.
    case_of_fields: Sides,
    /// What tells a kind from another, by its word.
    tags: Vec<String>,
}

/// What an attribute gives for a type that is written, and for one that is read.
#[derive(Clone, Default)]
struct Sides {
    writes: Option<String>,
    reads: Option<String>,
}

impl Sides {
    /// Takes `text` for the side that `side` names; for both where it names none.
    fn take(&mut self, side: Option<&str>, text: &str) {
        if side != Some("deserialize") {
            self.writes = Some(text.to_owned());
        }
        if side != Some("serialize") {
            self.reads = Some(text.to_owned());
        }
    }

    /// What it gives, and `other` for a side on which it gives nothing.
    fn or(&self, other: &Sides) -> Sides {
        Sides {
            writes: self.writes.clone().or_else(|| other.writes.clone()),
            reads: self.reads.clone().or_else(|| other.reads.clone()),
        }
    }
}

impl Serde {
    /// Takes in the words of an attribute. Those in brackets belong to the word before these, `of`.
    fn take_in(&mut self, tokens: &TokenStream, of: Option<&str>) {
        let mut at: Option<String> = None;
        for token in tokens.iter() {
            match token {
                TokenTree::Token(token, _) => {
                    if let Some((word, _)) = token.ident() {
                        self.words.insert(word.to_string());
                        at = Some(word.to_string());
                    } else if let TokenKind::Literal(text) = token.kind {
                        let text = text.symbol.as_str();
                        let side = of.and(at.as_deref());
                        match of.or(at.as_deref()) {
                            Some("rename") => self.name.take(side, text),
                            Some("alias") => self.aliases.push(text.to_owned()),
                            Some("rename_all") => self.case.take(side, text),
                            Some("rename_all_fields") => {
                                self.case_of_fields.take(side, text)
                            }
                            Some(word @ ("tag" | "content")) => {
                                self.tags.push(format!("{word} {text}"))
                            }
                            _ => {}
                        }
                    }
                }
                TokenTree::Delimited(_, _, _, inner) => {
                    self.take_in(inner, at.as_deref())
                }
            }
        }
    }

    /// How what the code calls `name` is stored, where its type gives it a `case`, which `write` applies.
    fn named(
        &self,
        name: &str,
        case: &Sides,
        write: fn(SerdeCase, &str) -> String,
    ) -> StoredName {
        let by = |own: &Option<String>, case: &Option<String>| {
            let case = case.as_deref().map(SerdeCase::from).unwrap_or_default();
            own.clone().unwrap_or_else(|| write(case, name))
        };
        let read = by(&self.name.reads, &case.reads);
        StoredName {
            writes: by(&self.name.writes, &case.writes),
            reads: [read]
                .into_iter()
                .chain(self.aliases.iter().cloned())
                .collect(),
        }
    }

    /// What tells the kinds of the type apart; nothing where it is their names around them.
    fn told_by(&self) -> Vec<String> {
        let bare = self.words.get("untagged").cloned();
        let mut told: Vec<String> = self.tags.iter().cloned().chain(bare).collect();
        told.sort();
        told
    }
}
