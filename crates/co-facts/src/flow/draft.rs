//! A crate's facts as they are put together.

use super::{
    Beside,
    Body,
    Inside,
    LeftOut,
    Name,
    Type,
    index::Found,
    stored::Head,
};
use std::{
    collections::HashMap,
    mem,
};

/// The facts of a crate that is being read.
#[derive(Debug, Default)]
pub struct Draft {
    /// Its name, as code writes it.
    pub krate: String,
    /// The folder of its package, as its files are named.
    pub package: String,
    /// The file that it begins with.
    pub root: String,
    /// Whether it is built with its tests.
    pub tests: bool,
    /// Whether it is built so that a number which is too large for its type ends the program.
    pub overflow: bool,
    /// The files that the compiler read for it.
    pub files: Vec<Name>,
    /// The files of code in its package's folder.
    pub around: Vec<Beside<Name>>,
    /// What those that it read hold beside the crate.
    pub left_out: Vec<LeftOut<Name>>,
    /// Its structs and enums, and the enums of others that its code branches by.
    pub types: Vec<Type<Name>>,
    /// Its functions and closures, each with its code.
    pub bodies: Vec<(Body<Name>, Inside<Name>)>,
    names: HashMap<String, Name>,
}

impl Draft {
    /// Nothing so far of the crate with this name.
    pub fn new(krate: String) -> Self {
        Self {
            krate,
            ..Self::default()
        }
    }

    /// The name that stands for `text`.
    pub fn name(&mut self, text: String) -> Name {
        // A crate has fewer texts than 2³²: the compiler itself numbers its names so.
        let next = Name(u32::try_from(self.names.len()).unwrap_or(u32::MAX));
        *self.names.entry(text).or_insert(next)
    }

    /// The facts as a file holds them.
    pub fn written(mut self) -> postcard::Result<Vec<u8>> {
        let mut texts: Vec<_> = mem::take(&mut self.names).into_iter().collect();
        texts.sort_unstable();
        // The stored numbers stand in the order of the texts, so that a text is found by halves.
        let mut order = vec![Name(0); texts.len()];
        for (at, (_, before)) in (0..).zip(&texts) {
            if let Some(name) = order.get_mut(before.0 as usize) {
                *name = Name(at);
            }
        }
        let mut to = |name: &Name| order.get(name.0 as usize).copied().unwrap_or(*name);
        let bodies: Vec<_> = self
            .bodies
            .iter()
            .map(|(body, inside)| (body.map(&mut to), inside.map(&mut to)))
            .collect();
        let mut found = Found::default();
        for (body, inside) in &bodies {
            found.add(body, inside);
        }
        let mut insides = Vec::new();
        let mut inside_ends = Vec::new();
        for (_, inside) in &bodies {
            insides = postcard::to_extend(inside, insides)?;
            inside_ends.push(insides.len());
        }
        let mut all = String::new();
        let mut text_ends = Vec::new();
        for (text, _) in &texts {
            all.push_str(text);
            text_ends.push(all.len());
        }
        let head = Head {
            krate: self.krate,
            package: self.package,
            root: self.root,
            tests: self.tests,
            overflow: self.overflow,
            text_ends,
            inside_ends,
            files: self.files.iter().map(&mut to).collect(),
            around: self.around.iter().map(|one| one.map(&mut to)).collect(),
            left_out: self.left_out.iter().map(|one| one.map(&mut to)).collect(),
            types: self.types.iter().map(|one| one.map(&mut to)).collect(),
            bodies: bodies.into_iter().map(|(body, _)| body).collect(),
            index: found.into(),
        };
        head.written(&all, &insides)
    }
}
