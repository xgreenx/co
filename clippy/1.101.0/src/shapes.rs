//! The types whose names a person or another program writes, since clap or serde reads them.

use co_facts::{
    Given,
    Shape,
    ShapeField,
    ShapeVariant,
};
use rustc_ast::{
    ast::LitKind,
    token::TokenKind,
    tokenstream::{
        TokenStream,
        TokenTree,
    },
};
use rustc_attr_ir::{
    AttrArgs,
    Attribute,
};
use rustc_hir::{
    HirId,
    def::DefKind,
    def_id::LocalDefId,
};
use rustc_middle::ty::{
    FieldDef,
    TyCtxt,
};

use crate::facts::{
    Heads as _,
    Reads as _,
};

/// The derives by which they are known.
const DERIVES: [&str; 5] = ["Args", "Deserialize", "Parser", "Subcommand", "ValueEnum"];
/// The derive that is told beside one of them: such a type is saved and read again.
const WRITES: &str = "Serialize";
/// The attributes that say more of them.
const ATTRIBUTES: [&str; 4] = ["arg", "command", "serde", "value"];

/// The types of a crate as clap and serde read them.
pub(crate) trait Shaped<'tcx> {
    /// Each of them.
    fn shapes(self) -> Vec<Shape>;

    /// The type `id`, where it derives one of [`DERIVES`].
    fn shape(self, id: LocalDefId) -> Option<Shape>;

    /// `fields` that this crate declares.
    fn shape_fields(
        self,
        fields: impl Iterator<Item = &'tcx FieldDef>,
    ) -> Vec<ShapeField>;

    /// What the attributes of `id` give.
    fn given(self, id: HirId) -> Vec<Given>;
}

impl<'tcx> Shaped<'tcx> for TyCtxt<'tcx> {
    fn shapes(self) -> Vec<Shape> {
        let types = self.hir_crate_items(()).definitions();
        let mut shapes: Vec<Shape> = types.filter_map(|id| self.shape(id)).collect();
        shapes.sort_unstable();
        shapes
    }

    fn shape(self, id: LocalDefId) -> Option<Shape> {
        let derives: Vec<String> = self
            .derived_by(id)
            .into_iter()
            .filter(|of| {
                let from = self.crate_name(of.krate);
                from.as_str().starts_with("clap") || from.as_str().starts_with("serde")
            })
            .map(|of| self.item_name(of).to_string())
            .filter(|name| name == WRITES || DERIVES.contains(&name.as_str()))
            .collect();
        if derives.iter().all(|name| name == WRITES) {
            return None;
        }
        let is_enum = self.def_kind(id) == DefKind::Enum;
        let (file, line, _) = self.lines(self.opt_item_ident(id)?.span);
        let of = self.adt_def(id);
        let variants = of.variants().iter().filter(|_| is_enum);
        let variants = variants.filter_map(|variant| {
            let own = variant.def_id.as_local()?;
            Some(ShapeVariant {
                name: variant.name.to_string(),
                line: self.lines(variant.ident(self).span).1,
                given: self.given(self.local_def_id_to_hir_id(own)),
                fields: self.shape_fields(variant.fields.iter()),
            })
        });
        Some(Shape {
            file,
            line,
            name: self.item_name(id).to_string(),
            path: self.path_of(id.to_def_id()),
            derives,
            is_enum,
            given: self.given(self.local_def_id_to_hir_id(id)),
            fields: match is_enum {
                true => Vec::new(),
                false => self.shape_fields(of.all_fields()),
            },
            variants: variants.collect(),
        })
    }

    fn shape_fields(
        self,
        fields: impl Iterator<Item = &'tcx FieldDef>,
    ) -> Vec<ShapeField> {
        let fields = fields.filter_map(|field| {
            let own = field.did.as_local()?;
            let name = field.name.as_str();
            let of = self
                .type_of(field.did)
                .instantiate_identity()
                .skip_norm_wip();
            let text = self.sess.source_map().span_to_snippet(self.type_span(own));
            let of_named = self.named_in(of).into_iter();
            Some(ShapeField {
                name: (!name.starts_with(|first: char| first.is_ascii_digit()))
                    .then(|| name.to_owned()),
                line: self.lines(field.ident(self).span).1,
                of: text.unwrap_or_default().split_whitespace().collect(),
                holds: of_named.map(|of| self.path_of(of)).collect(),
                given: self.given(self.local_def_id_to_hir_id(own)),
            })
        });
        fields.collect()
    }

    fn given(self, id: HirId) -> Vec<Given> {
        let attributes = self.hir_attrs(id).iter();
        let given = attributes.filter_map(|attribute| {
            let Attribute::DeriveHelper(written) = attribute else {
                return None;
            };
            let word = written.path.segments.last()?.as_str().to_owned();
            if !ATTRIBUTES.contains(&word.as_str()) {
                return None;
            }
            let AttrArgs::Delimited(args) = &written.args else {
                return None;
            };
            Some(Given {
                word,
                text: String::new(),
                texts: Vec::new(),
                within: args.tokens.words(self),
            })
        });
        given.collect()
    }
}

/// What stands in the brackets of an attribute.
trait Words {
    /// Each part between two commas.
    fn words(&self, tcx: TyCtxt<'_>) -> Vec<Given>;

    /// Each text in it.
    fn texts(&self) -> Vec<String>;
}

impl Words for TokenStream {
    fn words(&self, tcx: TyCtxt<'_>) -> Vec<Given> {
        let trees: Vec<&TokenTree> = self.iter().collect();
        let parts = trees.split(|tree| {
            matches!(tree, TokenTree::Token(token, _) if token.kind == TokenKind::Comma)
        });
        let given = parts.filter_map(|part| {
            let (first, last) = (part.first()?, part.last()?);
            let text = tcx
                .sess
                .source_map()
                .span_to_snippet(first.span().to(last.span()))
                .unwrap_or_default();
            // The word is the last one of its path.
            let named = part.iter().take_while(|tree| {
                matches!(tree, TokenTree::Token(token, _)
                    if token.is_ident() || token.kind == TokenKind::PathSep)
            });
            let named = named.count();
            let word = part.get(named.checked_sub(1)?)?;
            let TokenTree::Token(token, _) = word else {
                return None;
            };
            let rest = TokenStream::new(
                part.iter()
                    .skip(named)
                    .map(|tree| (*tree).clone())
                    .collect(),
            );
            let (texts, within) = match part.get(named) {
                Some(TokenTree::Delimited(_, _, _, inner)) => {
                    (Vec::new(), inner.words(tcx))
                }
                _ => (rest.texts(), Vec::new()),
            };
            Some(Given {
                word: token.ident()?.0.name.to_string(),
                text: text.split_whitespace().collect(),
                texts,
                within,
            })
        });
        given.collect()
    }

    fn texts(&self) -> Vec<String> {
        let texts = self.iter().flat_map(|tree| match tree {
            TokenTree::Token(token, _) => {
                let TokenKind::Literal(lit) = token.kind else {
                    return Vec::new();
                };
                match LitKind::from_token_lit(lit) {
                    Ok(LitKind::Str(text, _)) => vec![text.to_string()],
                    _ => Vec::new(),
                }
            }
            TokenTree::Delimited(_, _, _, inner) => inner.texts(),
        });
        texts.collect()
    }
}
