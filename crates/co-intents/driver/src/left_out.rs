//! What stands in a crate's files behind a condition that does not hold.

use std::{
    mem,
    path::{
        Path,
        PathBuf,
    },
};

use co_intents::facts::LeftOut;
use rustc_ast::{
    Arm,
    AssocItem,
    Attribute,
    HasAttrs as _,
    Inline,
    Item,
    ItemKind,
    MetaItemInner,
    ModKind,
    Stmt,
    StmtKind,
    visit::{
        self,
        AssocCtxt,
        Visitor,
    },
};
use rustc_parse::lexer::StripTokens;
use rustc_session::Session;
use rustc_span::{
    SourceFile,
    Span,
    sym,
};

use crate::bodies::Reader;

impl Reader<'_> {
    /// Takes in what `file` holds and the crate has not.
    pub(crate) fn leave_out(&mut self, file: &SourceFile) {
        let sess = self.tcx.sess;
        let Some(text) = &file.src else {
            return;
        };
        let parser = rustc_parse::new_parser_from_source_str(
            &sess.psess,
            file.name.clone(),
            text.to_string(),
            StripTokens::ShebangAndFrontmatter,
        );
        let mut parser = match parser {
            Ok(parser) => parser,
            Err(errors) => return errors.into_iter().for_each(|error| error.cancel()),
        };
        let code = match parser.parse_crate_mod() {
            Ok(code) => code,
            // A piece that a build script wrote is no whole file.
            Err(error) => return error.cancel(),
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
            let out = LeftOut {
                file: self.draft.name(file),
                line,
                last,
                name: found.name.map(|name| self.draft.name(name)),
                needs: self.draft.name(found.needs),
                test: found.test,
                module: module.map(|module| self.draft.name(module)),
            };
            self.draft.left_out.push(out);
        }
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
    needs: String,
    test: bool,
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
    ) -> bool {
        let needs = attributes.iter().find_map(|one| {
            let given = one.meta_item_list().unwrap_or_default();
            let given = given.first().filter(|_| one.has_name(sym::cfg))?;
            (!given.holds(self.sess)).then(|| (one.span, given.needs_test()))
        });
        let Some((needs, test)) = needs else {
            return false;
        };
        let needs = self.sess.source_map().span_to_snippet(needs);
        self.found.push(Found {
            span,
            name,
            needs: needs.unwrap_or_default(),
            test,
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
        if self.leaves(&item.attrs, item.span, name, self.module(item)) {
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
        if !self.leaves(&item.attrs, item.span, name, None) {
            visit::walk_assoc_item(self, item, context);
        }
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        // An item tells of itself.
        if matches!(statement.kind, StmtKind::Item(_))
            || !self.leaves(statement.attrs(), statement.span, None, None)
        {
            visit::walk_stmt(self, statement);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !self.leaves(&arm.attrs, arm.span, None, None) {
            visit::walk_arm(self, arm);
        }
    }
}

/// A condition of `cfg`.
trait Condition {
    /// Whether it holds in a test alone.
    fn needs_test(&self) -> bool;

    /// Whether it holds in the build of `sess`. One that is not known does.
    fn holds(&self, sess: &Session) -> bool;
}

impl Condition for MetaItemInner {
    fn needs_test(&self) -> bool {
        let inner = self.meta_item_list().unwrap_or_default();
        self.is_word() && self.has_name(sym::test)
            || self.has_name(sym::all) && inner.iter().any(Condition::needs_test)
            || self.has_name(sym::any)
                && !inner.is_empty()
                && inner.iter().all(Condition::needs_test)
    }

    fn holds(&self, sess: &Session) -> bool {
        if let Some(is) = self.boolean_literal() {
            return is;
        }
        let set = |value| {
            let name = self.name();
            name.is_none_or(|name| sess.config.contains(&(name, value)))
        };
        let mut inner = self.meta_item_list().unwrap_or_default().iter();
        match (self.name(), self.value_str()) {
            (Some(sym::all), _) => inner.all(|one| one.holds(sess)),
            (Some(sym::any), _) => inner.any(|one| one.holds(sess)),
            (Some(sym::not), _) => !inner.any(|one| one.holds(sess)),
            (_, Some(value)) => set(Some(value)),
            _ => !self.is_word() || set(None),
        }
    }
}
