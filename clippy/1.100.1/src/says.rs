//! The texts that code holds, as they are written.

use co_facts::Said;
use rustc_hir::def_id::LocalDefId;
use rustc_lexer::{
    FrontmatterAllowed,
    LiteralKind,
    TokenKind,
};
use rustc_middle::ty::TyCtxt;

/// The most bytes of a text that are kept: a longer one is no word, path or option.
const LONGEST: usize = 400;

/// An item as its texts are read.
pub(crate) trait Saying {
    /// The texts in `id`, those that a macro is given too.
    fn says(self, id: LocalDefId) -> Vec<Said>;
}

impl Saying for TyCtxt<'_> {
    fn says(self, id: LocalDefId) -> Vec<Said> {
        let span = self.hir_span_with_body(self.local_def_id_to_hir_id(id));
        let written = self.sess.source_map().span_to_snippet(span);
        let mut said: Vec<Said> = Vec::new();
        let mut before = Before::Other;
        for (kind, text) in written.unwrap_or_default().tokens() {
            before = match kind {
                TokenKind::Whitespace
                | TokenKind::LineComment { .. }
                | TokenKind::BlockComment { .. } => continue,
                TokenKind::OpenBracket => Before::List,
                TokenKind::Comma if before == Before::Text => Before::Comma,
                TokenKind::Literal { kind, .. } if kind.is_text() => {
                    let text = text.trim_start_matches(['r', '#']).trim_end_matches('#');
                    let text = text.trim_matches('"');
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
}

impl Textual for LiteralKind {
    fn is_text(self) -> bool {
        matches!(
            self,
            LiteralKind::Str { terminated: true } | LiteralKind::RawStr { .. }
        )
    }
}
