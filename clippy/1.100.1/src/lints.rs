//! The lints that need to see one crate alone: free functions that belong on a type, and the types that serde stores.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
};

use co_facts::{
    ENDING,
    Free,
    Held,
    SerdeCase,
    Stored,
    StoredAs,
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
        CrateNum,
        LOCAL_CRATE,
        LocalDefId,
    },
};
use rustc_middle::ty::{
    self,
    Ty,
    TyCtxt,
};
use rustc_span::{
    Span,
    sym,
};

use crate::{
    facts::Reads as _,
    forms::Forms as _,
    written::Written,
};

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
    /// The free functions that may belong on the type of their first parameter, but for those that `written` tells a macro
    /// or a framework wants free.
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Free)>;

    /// The types of its program that serde writes and reads.
    fn stored(self) -> Vec<Stored>;
}

impl<'tcx> Lints<'tcx> for TyCtxt<'tcx> {
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Free)> {
        let functions = self.hir_crate_items(()).definitions();
        let functions = functions.filter(|id| {
            self.def_kind(*id) == DefKind::Fn && !self.def_span(*id).from_expansion()
        });
        let free = functions.filter_map(|id| {
            let name = self.item_name(id);
            let span = self.item_ident(id).span;
            let (file, line, _) = self.lines(span);
            let place = (file, line);
            if written.handed.contains_key(&place)
                || written.named.contains(name.as_str())
            {
                return None;
            }
            let ((file, line), signature) = (place, self.signature(id)?);
            let (takes, lent) = self.taken(*signature.inputs().first()?)?;
            let output = match self.asyncness(id).is_async() {
                true => self.get_impl_future_output_ty(signature.output())?,
                false => signature.output(),
            };
            let free = Free {
                file,
                line,
                name: name.to_string(),
                takes,
                lent,
                gives: self.given(output),
            };
            Some((span, free))
        });
        free.collect()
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

/// What a function takes and gives.
trait Takes<'tcx> {
    /// The parameters and the answer of the function `id`; none where its first parameter has no name.
    fn signature(self, id: LocalDefId) -> Option<ty::FnSig<'tcx>>;

    /// The type that a parameter of type `of` holds, and whether it is borrowed; none of a part of the language, and of
    /// what a trait stands for.
    fn taken(self, of: Ty<'tcx>) -> Option<(Held, bool)>;

    /// The types that a value of type `of` holds; none where one of them has no name.
    fn given(self, of: Ty<'tcx>) -> Option<Vec<Held>>;

    /// Whether the crate `of` is one of the workspace, which left its facts beside what was made of it.
    fn is_ours(self, of: CrateNum) -> bool;

    /// Whether `of` holds a value alone: two of them compare, or a list of others makes one. A type of the workspace is none,
    /// and no record, whose fields everybody reads.
    fn is_value(self, of: ty::AdtDef<'tcx>) -> bool;
}

impl<'tcx> Takes<'tcx> for TyCtxt<'tcx> {
    fn signature(self, id: LocalDefId) -> Option<ty::FnSig<'tcx>> {
        // An extractor taken apart is a web framework's handler, and an unnamed parameter answers a signature that another
        // function asks for.
        let first = self.hir_maybe_body_owned_by(id)?.params.first()?;
        let signature = self.fn_sig(id).instantiate_identity().skip_norm_wip();
        matches!(first.pat.kind, PatKind::Binding(..)).then(|| signature.skip_binder())
    }

    fn taken(self, of: Ty<'tcx>) -> Option<(Held, bool)> {
        match of.kind() {
            ty::Ref(_, inner, _) => self.taken(*inner).map(|(held, _)| (held, true)),
            ty::Adt(adt, args) => {
                let name = self.item_name(adt.did());
                match AROUND.contains(&name.as_str()) && !adt.did().is_local() {
                    true => self.taken(args.types().next()?),
                    false => {
                        let held = Held {
                            path: self.path_of(adt.did()),
                            is_value: self.is_value(*adt),
                        };
                        Some((held, false))
                    }
                }
            }
            _ => None,
        }
    }

    fn given(self, of: Ty<'tcx>) -> Option<Vec<Held>> {
        match of.kind() {
            ty::Tuple(parts) => {
                let parts: Option<Vec<_>> =
                    parts.iter().map(|part| self.given(part)).collect();
                parts.map(|parts| parts.concat())
            }
            ty::Array(part, _) => self.given(*part),
            ty::Dynamic(..) | ty::Alias(..) => None,
            ty::Adt(_, args) => {
                let within = args.types().next().map(|part| self.given(part));
                let mut held = within.unwrap_or_else(|| Some(Vec::new()))?;
                held.extend(self.taken(of).map(|(held, _)| held));
                Some(held)
            }
            _ => Some(Vec::new()),
        }
    }

    fn is_ours(self, of: CrateNum) -> bool {
        let has_facts = |made: &PathBuf| {
            let name = made.file_name().and_then(|name| name.to_str());
            name.and_then(|name| name.strip_prefix("lib"))
                .is_some_and(|name| {
                    made.with_file_name(name).with_extension(ENDING).is_file()
                })
        };
        of == LOCAL_CRATE || self.used_crate_source(of).paths().any(has_facts)
    }

    fn is_value(self, of: ty::AdtDef<'tcx>) -> bool {
        let is_record = of.is_struct()
            && !self.is_standard(of.did())
            && of.non_enum_variant().ctor.is_none()
            && of.all_fields().any(|field| field.vis.is_public());
        let whole = self
            .type_of(of.did())
            .instantiate_identity()
            .skip_norm_wip();
        let tells = [
            self.lang_items().eq_trait(),
            self.get_diagnostic_item(sym::FromIterator),
        ];
        !self.is_ours(of.did().krate)
            && !is_record
            && tells
                .into_iter()
                .flatten()
                .any(|of| self.non_blanket_impls_for_ty(of, whole).next().is_some())
    }
}

/// How serde stores a type.
trait Stores {
    /// Whether the type `id` is written and read by serde's derives.
    fn is_stored(self, id: LocalDefId) -> bool;

    /// Whether the type `id` derives the trait `wanted` of serde.
    fn derives_of_serde(self, id: LocalDefId, wanted: &str) -> bool;

    /// The form of the type `id`.
    fn stored_form(self, id: LocalDefId) -> Stored;

    /// What the attributes of `id` tell serde.
    fn serde(self, id: HirId) -> Serde;
}

impl Stores for TyCtxt<'_> {
    fn is_stored(self, id: LocalDefId) -> bool {
        let derives = |wanted: &str| self.derives_of_serde(id, wanted);
        // One for a type of another crate gives that one's form.
        let words = self.serde(self.local_def_id_to_hir_id(id)).words;
        (derives("Serialize") || derives("Deserialize")) && !words.contains("remote")
    }

    fn derives_of_serde(self, id: LocalDefId, wanted: &str) -> bool {
        self.derived_by(id).into_iter().any(|of| {
            self.crate_name(of.krate).as_str().starts_with("serde")
                && self.item_name(of).as_str() == wanted
        })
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
            reads_as: whole
                .through(&["from", "try_from"])
                .map(|named| self.read_as(id, named)),
            writes_as: whole
                .through(&["into"])
                .map(|named| self.written_as(id, named)),
            is_half: ["Serialize", "Deserialize"]
                .iter()
                .any(|wanted| !self.derives_of_serde(id, wanted)),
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
                    // What a function of its own makes of it, its type does not tell.
                    of: told
                        .through(&["with", "deserialize_with", "serialize_with"])
                        .map_or_else(
                            || self.shape(of),
                            |by| StoredAs::Other(format!("by {by}")),
                        ),
                    may_go: has(&["skip_serializing_if"]),
                });
            }
        }
        if whole.words.contains("transparent")
            && let [only] = form.fields.as_slice()
        {
            let of = Some(only.of.clone());
            (form.reads_as, form.writes_as) = (of.clone(), of);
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
    /// The types and functions that read or write it, each by the word that names it.
    through: BTreeMap<String, String>,
}

/// The words that name a type or a function by which something is read or written.
const THROUGH: [&str; 6] = [
    "deserialize_with",
    "from",
    "into",
    "serialize_with",
    "try_from",
    "with",
];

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
                            Some(word) if THROUGH.contains(&word) => {
                                self.through.insert(word.to_owned(), text.to_owned());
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

    /// What the first of `words` that stands there names.
    fn through(&self, words: &[&str]) -> Option<&str> {
        let mut named = words.iter().filter_map(|word| self.through.get(*word));
        named.next().map(String::as_str)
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
