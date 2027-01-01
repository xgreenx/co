//! The texts that code holds.

use co_facts::Said;
use rustc_ast::{
    ast,
    token::{
        Lit,
        LitKind,
    },
};
use rustc_hir::{
    def::DefKind,
    def_id::LocalDefId,
};
use rustc_lexer::{
    FrontmatterAllowed,
    LiteralKind,
    TokenKind,
};
use rustc_middle::ty::TyCtxt;
use rustc_span::Symbol;

/// The most bytes of a text that are kept: a longer one is no word, path or option.
const LONGEST: usize = 400;

/// An item as its texts are read.
pub(crate) trait Saying {
    /// The texts in `id`, those that a macro is given too. What a macro makes says what the macro is given.
    fn says(self, id: LocalDefId) -> Vec<Said>;
}

impl Saying for TyCtxt<'_> {
    fn says(self, id: LocalDefId) -> Vec<Said> {
        // The functions of a trait are items of their own.
        if self.def_kind(id) == DefKind::Trait {
            return Vec::new();
        }
        let span = self.hir_span_with_body(self.local_def_id_to_hir_id(id));
        let written = self
            .sess
            .source_map()
            .span_to_snippet(span.source_callsite());
        written.unwrap_or_default().said()
    }
}

/// Code as it is written.
pub(crate) trait Worded {
    /// The texts in it.
    fn said(&self) -> Vec<Said>;
}

impl Worded for str {
    fn said(&self) -> Vec<Said> {
        let mut said: Vec<Said> = Vec::new();
        let mut before = Before::Other;
        for (kind, text) in self.tokens() {
            before = match kind {
                TokenKind::Whitespace
                | TokenKind::LineComment { .. }
                | TokenKind::BlockComment { .. } => continue,
                TokenKind::OpenBracket => Before::List,
                TokenKind::Comma if before == Before::Text => Before::Comma,
                TokenKind::Literal { kind, .. } if kind.is_text() => {
                    let text = kind.meant(text);
                    let text = text.get(..text.floor_char_boundary(LONGEST));
                    let text = text.unwrap_or_default().to_owned();
                    match said.last_mut().filter(|_| before == Before::Comma) {
                        Some(said) => said.texts.push(text),
                        None => said.push(Said {
                            texts: vec![text],
                            leads: before == Before::List,
                        }),
                    }
                    Before::Text
                }
                _ => Before::Other,
            };
        }
        said
    }
}

/// What stands before a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// The bracket that opens a list.
    List,
    Text,
    /// The comma behind a text.
    Comma,
    Other,
}

/// Code as the compiler takes it apart.
pub(crate) trait Tokens {
    /// Each token with its text.
    fn tokens(&self) -> impl Iterator<Item = (TokenKind, &str)>;
}

impl Tokens for str {
    fn tokens(&self) -> impl Iterator<Item = (TokenKind, &str)> {
        let mut at = 0;
        rustc_lexer::tokenize(self, FrontmatterAllowed::No).map(move |token| {
            let from = at;
            at += token.len as usize;
            (token.kind, self.get(from..at).unwrap_or_default())
        })
    }
}

/// A literal as it is written.
pub(crate) trait Textual {
    /// Whether it is a text.
    fn is_text(self) -> bool;

    /// The text that is meant by `written`, such a literal with its quotes: what a backslash begins stands for another
    /// letter.
    fn meant(self, written: &str) -> String;
}

impl Textual for LiteralKind {
    fn is_text(self) -> bool {
        matches!(
            self,
            LiteralKind::Str { terminated: true } | LiteralKind::RawStr { .. }
        )
    }

    fn meant(self, written: &str) -> String {
        let within = written.split_once('"').map_or("", |(_, text)| text);
        let within = within.rsplit_once('"').map_or("", |(text, _)| text);
        if matches!(self, LiteralKind::RawStr { .. }) {
            return within.to_owned();
        }
        let written = Lit::new(LitKind::Str, Symbol::intern(within), None);
        match ast::LitKind::from_token_lit(written) {
            Ok(ast::LitKind::Str(text, _)) => text.to_string(),
            _ => within.to_owned(),
        }
    }
}
