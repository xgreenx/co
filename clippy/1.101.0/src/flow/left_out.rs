//! What stands in a crate's files behind a condition that does not hold.

use std::{
    collections::BTreeSet,
    fs,
    mem,
    path::{
        Path,
        PathBuf,
    },
};

use co_facts::flow::LeftOut;
use rustc_ast::{
    Arm,
    AssocItem,
    Attribute,
    CRATE_NODE_ID,
    Crate,
    Expr,
    ExprField,
    ExprKind,
    FieldDef,
    HasAttrs as _,
    Inline,
    Item,
    ItemKind,
    MacCall,
    ModKind,
    Param,
    PatField,
    Path as Named,
    Stmt,
    StmtKind,
    Variant,
    attr::data_structures::CfgEntry,
    tokenstream::{
        TokenStream,
        TokenTree,
    },
    visit::{
        self,
        AssocCtxt,
        Visitor,
    },
};
use rustc_attr_ir::target::{
    AstTarget,
    Target,
};
use rustc_attr_parsing::{
    AttributeParser,
    AttributeSafety,
    CFG_TEMPLATE,
    ShouldEmit,
    eval_config_entry,
    parse_cfg,
    parser::AllowExprMetavar,
};
use rustc_errors::{
    DiagCtxt,
    emitter::SilentEmitter,
};
use rustc_parse::lexer::StripTokens;
use rustc_session::{
    Session,
    parse::ParseSess,
};
use rustc_span::{
    FileName,
    SourceFile,
    Span,
    sym,
};

use super::bodies::Reader;

impl Reader<'_> {
    /// The names in a file that the compiler did not read for the crate; all its words where it is no whole file of Rust.
    pub(crate) fn words_of(&self, file: &Path) -> BTreeSet<String> {
        let Ok(text) = fs::read_to_string(file) else {
            return BTreeSet::new();
        };
        let name = FileName::Custom(file.display().to_string());
        match self.tcx.sess.parsed(name, text.clone()) {
            Some(code) => {
                let mut words = Words::default();
                visit::walk_crate(&mut words, &code);
                words.0
            }
            None => {
                let words = text.split(|one: char| one != '_' && !one.is_alphanumeric());
                let words = words.filter(|word| !word.is_empty());
                words.map(str::to_owned).collect()
            }
        }
    }

    /// Takes in what `file` holds and the crate has not.
    pub(crate) fn leave_out(&mut self, file: &SourceFile) {
        let sess = self.tcx.sess;
        let Some(text) = &file.src else {
            return;
        };
        // A piece that a build script wrote is no whole file.
        let Some(code) = sess.parsed(file.name.clone(), text.to_string()) else {
            return;
        };
        let path = PathBuf::from(file.name.prefer_local_unconditionally().to_string());
        let is_root = sess
            .local_crate_source_file()
            .and_then(|root| root.local_path().map(Path::to_owned))
            .is_some_and(|root| root == path);
        let holds_modules = is_root || path.file_name() == Some("mod.rs".as_ref());
        let beside = path.parent().unwrap_or(&path).to_owned();
        let mut left = Left {
            sess,
            folder: match holds_modules {
                true => beside.clone(),
                false => path.with_extension(""),
            },
            beside,
            found: Vec::new(),
        };
        visit::walk_crate(&mut left, &code);
        for found in left.found {
            let (file, line, last) = self.lines(found.span);
            let module = found.module.map(|module| module.display().to_string());
            let words = found.words.into_iter().map(|word| self.draft.name(word));
            let words = words.collect();
            let out = LeftOut {
                file: self.draft.name(file),
                line,
                last,
                name: found.name.map(|name| self.draft.name(name)),
                needs: found.needs.map(|needs| self.draft.name(needs)),
                test: found.test,
                words,
                module: module.map(|module| self.draft.name(module)),
            };
            self.draft.left_out.push(out);
        }
    }
}

trait Parsed {
    /// The code of a file, where it is a whole one without a fault. Nothing is said of a fault, and the crate compiles.
    fn parsed(&self, name: FileName, text: String) -> Option<Crate>;
}

impl Parsed for Session {
    fn parsed(&self, name: FileName, text: String) -> Option<Crate> {
        let quiet = DiagCtxt::new(Box::new(SilentEmitter));
        let sess = ParseSess::with_dcx(quiet, self.psess.clone_source_map());
        let strip = StripTokens::ShebangAndFrontmatter;
        let parser = rustc_parse::new_parser_from_source_str(&sess, name, text, strip);
        let code = match parser {
            Ok(mut parser) => parser.parse_crate_mod().map_err(|error| error.cancel()),
            Err(errors) => Err(errors.into_iter().for_each(|error| error.cancel())),
        };
        code.ok().filter(|_| sess.dcx().has_errors().is_none())
    }
}

/// What is left out of a file.
struct Left<'s> {
    sess: &'s Session,
    /// The folder of the file.
    beside: PathBuf,
    /// The folder for the files of a module that is named here.
    folder: PathBuf,
    found: Vec<Found>,
}

struct Found {
    span: Span,
    name: Option<String>,
    needs: Option<String>,
    test: bool,
    words: BTreeSet<String>,
    module: Option<PathBuf>,
}

impl Left<'_> {
    /// Whether one of `attributes` leaves out what stands below them, which it then takes in.
    fn leaves(
        &mut self,
        attributes: &[Attribute],
        span: Span,
        name: Option<String>,
        module: Option<PathBuf>,
        walk: impl FnOnce(&mut Words),
    ) -> bool {
        let needs = attributes.iter().find_map(|one| {
            let needs = one.condition(self.sess)?;
            let holds = eval_config_entry(self.sess, &needs).as_bool();
            (!holds).then(|| (one.span, needs.needs_test()))
        });
        let Some((needs, test)) = needs else {
            return false;
        };
        let needs = self.sess.source_map().span_to_snippet(needs);
        let mut words = Words::default();
        walk(&mut words);
        self.found.push(Found {
            span,
            name,
            needs: Some(needs.unwrap_or_default()),
            test,
            words: words.0,
            module,
        });
        true
    }

    /// The path that the files of this module begin with, where it has files of its own.
    fn module(&self, item: &Item) -> Option<PathBuf> {
        let ItemKind::Mod(_, name, ModKind::Unloaded) = &item.kind else {
            return None;
        };
        let given = item.attrs.iter().filter(|one| one.has_name(sym::path));
        let given = given.filter_map(|one| one.value_str()).next();
        Some(match given {
            Some(path) => self.beside.join(path.as_str()).with_extension(""),
            None => self.folder.join(name.as_str()),
        })
    }
}

impl<'ast> Visitor<'ast> for Left<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let name = item.kind.ident().map(|name| name.to_string());
        if self.leaves(&item.attrs, item.span, name, self.module(item), |words| {
            words.visit_item(item)
        }) {
            return;
        }
        if let ItemKind::Mod(_, name, ModKind::Loaded(_, Inline::Yes, _)) = &item.kind {
            let within = self.folder.join(name.as_str());
            let around = mem::replace(&mut self.folder, within);
            visit::walk_item(self, item);
            self.folder = around;
        } else {
            visit::walk_item(self, item);
        }
    }

    fn visit_assoc_item(&mut self, item: &'ast AssocItem, context: AssocCtxt) {
        let name = item.kind.ident().map(|name| name.to_string());
        if !self.leaves(&item.attrs, item.span, name, None, |words| {
            words.visit_assoc_item(item, context)
        }) {
            visit::walk_assoc_item(self, item, context);
        }
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        // An item tells of itself.
        if matches!(statement.kind, StmtKind::Item(_))
            || !self.leaves(statement.attrs(), statement.span, None, None, |words| {
                words.visit_stmt(statement)
            })
        {
            visit::walk_stmt(self, statement);
        }
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        let name = Some(variant.ident.to_string());
        if !self.leaves(&variant.attrs, variant.span, name, None, |words| {
            words.visit_variant(variant)
        }) {
            visit::walk_variant(self, variant);
        }
    }

    fn visit_field_def(&mut self, field: &'ast FieldDef) {
        let name = field.ident.map(|name| name.to_string());
        if !self.leaves(&field.attrs, field.span, name, None, |words| {
            words.visit_field_def(field)
        }) {
            visit::walk_field_def(self, field);
        }
    }

    fn visit_expr_field(&mut self, field: &'ast ExprField) {
        let name = Some(field.ident.to_string());
        if !self.leaves(&field.attrs, field.span, name, None, |words| {
            words.visit_expr_field(field)
        }) {
            visit::walk_expr_field(self, field);
        }
    }

    fn visit_pat_field(&mut self, field: &'ast PatField) {
        let name = Some(field.ident.to_string());
        if !self.leaves(&field.attrs, field.span, name, None, |words| {
            words.visit_pat_field(field)
        }) {
            visit::walk_pat_field(self, field);
        }
    }

    fn visit_param(&mut self, given: &'ast Param) {
        if !self.leaves(&given.attrs, given.span, None, None, |words| {
            words.visit_param(given)
        }) {
            visit::walk_param(self, given);
        }
    }

    fn visit_mac_call(&mut self, call: &'ast MacCall) {
        if call.args.tokens.names_cfg() {
            self.found.push(Found {
                span: call.span(),
                name: call.path.segments.last().map(|last| last.ident.to_string()),
                needs: None,
                test: false,
                words: call.args.tokens.words(),
                module: None,
            });
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !self.leaves(&arm.attrs, arm.span, None, None, |words| {
            words.visit_arm(arm)
        }) {
            visit::walk_arm(self, arm);
        }
    }
}

/// The names in some code: the words of its paths, its fields, its method calls and the words of its macros' calls.
#[derive(Default)]
struct Words(BTreeSet<String>);

impl<'ast> Visitor<'ast> for Words {
    fn visit_path(&mut self, path: &'ast Named) {
        let words = path.segments.iter().map(|one| one.ident.to_string());
        self.0.extend(words);
        visit::walk_path(self, path);
    }

    fn visit_expr(&mut self, expression: &'ast Expr) {
        match &expression.kind {
            ExprKind::MethodCall(call) => {
                self.0.insert(call.seg.ident.to_string());
            }
            ExprKind::Field(_, field) => {
                self.0.insert(field.to_string());
            }
            _ => {}
        }
        visit::walk_expr(self, expression);
    }

    fn visit_expr_field(&mut self, field: &'ast ExprField) {
        self.0.insert(field.ident.to_string());
        visit::walk_expr_field(self, field);
    }

    fn visit_pat_field(&mut self, field: &'ast PatField) {
        self.0.insert(field.ident.to_string());
        visit::walk_pat_field(self, field);
    }

    fn visit_mac_call(&mut self, call: &'ast MacCall) {
        self.0.extend(call.args.tokens.words());
        visit::walk_mac(self, call);
    }
}

trait NamesCfg {
    /// Whether `cfg` stands among these words.
    fn names_cfg(&self) -> bool;
    /// The names among them.
    fn words(&self) -> BTreeSet<String>;
}

impl NamesCfg for TokenStream {
    fn names_cfg(&self) -> bool {
        self.iter().any(|one| match one {
            TokenTree::Token(word, _) => word.is_ident_named(sym::cfg),
            TokenTree::Delimited(.., within) => within.names_cfg(),
        })
    }

    fn words(&self) -> BTreeSet<String> {
        let words = self.iter().flat_map(|one| match one {
            TokenTree::Token(word, _) => word
                .ident()
                .map(|(name, _)| name.to_string())
                .into_iter()
                .collect(),
            TokenTree::Delimited(.., within) => within.words(),
        });
        words.collect()
    }
}

trait Attributes {
    /// What this attribute asks, where it is a `cfg`.
    fn condition(&self, sess: &Session) -> Option<CfgEntry>;
}

impl Attributes for Attribute {
    fn condition(&self, sess: &Session) -> Option<CfgEntry> {
        if !self.has_name(sym::cfg) {
            return None;
        }
        AttributeParser::parse_single(
            sess,
            self,
            self.span,
            CRATE_NODE_ID,
            AstTarget::None(Target::Crate),
            None,
            ShouldEmit::Nothing,
            parse_cfg,
            &CFG_TEMPLATE,
            AllowExprMetavar::Yes,
            AttributeSafety::Normal,
        )
    }
}

trait Condition {
    /// Whether it holds in a test alone.
    fn needs_test(&self) -> bool;
}

impl Condition for CfgEntry {
    fn needs_test(&self) -> bool {
        match self {
            CfgEntry::All(all, _) => all.iter().any(Condition::needs_test),
            CfgEntry::Any(any, _) => {
                !any.is_empty() && any.iter().all(Condition::needs_test)
            }
            CfgEntry::NameValue { name, value, .. } => {
                *name == sym::test && value.is_none()
            }
            CfgEntry::Not(..) | CfgEntry::Bool(..) | CfgEntry::Version(..) => false,
        }
    }
}
