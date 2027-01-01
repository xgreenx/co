//! Which of the types that a program saves a change alters or takes away.

use co_facts::{
    Find,
    Given,
    Shape,
    ShapeField,
    ShapeVariant,
};
use std::collections::{
    BTreeSet,
    HashMap,
    HashSet,
};

/// The lint that asks about a saved type.
pub const STORED: &str = "stored-form";

/// A type that serde writes and reads again.
pub(crate) trait Saved: Sized {
    /// The saved types of `before` that stand otherwise in `after`, or no more. One that only moved is none.
    fn changed(before: &[Self], after: &[Self]) -> Vec<Find>;

    /// Whether serde writes it and reads it.
    fn is_saved(&self) -> bool;

    /// What of it is saved, wherever it stands.
    fn form(&self) -> Self;

    /// The find that says that it `went` that way.
    fn find(&self, went: &str) -> Find;
}

impl Saved for Shape {
    fn changed(before: &[Shape], after: &[Shape]) -> Vec<Find> {
        let saved = || after.iter().filter(|shape| shape.is_saved());
        let stands: HashMap<&str, &Shape> =
            saved().map(|shape| (shape.path.as_str(), shape)).collect();
        let stood: HashSet<&str> =
            before.iter().map(|shape| shape.path.as_str()).collect();
        let came: BTreeSet<Shape> = saved()
            .filter(|shape| !stood.contains(shape.path.as_str()))
            .map(Shape::form)
            .collect();
        let finds = before.iter().filter(|shape| shape.is_saved());
        let finds = finds.filter_map(|was| match stands.get(was.path.as_str()) {
            Some(now) => (now.form() != was.form()).then(|| now.find("changed")),
            None => (!came.contains(&was.form())).then(|| was.find("is gone")),
        });
        finds.collect()
    }

    fn is_saved(&self) -> bool {
        ["Deserialize", "Serialize"]
            .iter()
            .all(|wanted| self.derives.iter().any(|one| one == wanted))
    }

    fn form(&self) -> Shape {
        let of_serde = |given: &[Given]| -> Vec<Given> {
            let given = given.iter().filter(|one| one.word == "serde");
            given.cloned().collect()
        };
        let fields = |fields: &[ShapeField]| -> Vec<ShapeField> {
            let form = |field: &ShapeField| ShapeField {
                name: field.name.clone(),
                line: 0,
                of: field.of.clone(),
                holds: Vec::new(),
                given: of_serde(&field.given),
            };
            let forms = fields.iter().map(form);
            forms.filter(|field| !field.given.skip()).collect()
        };
        let variants = self.variants.iter().map(|variant| ShapeVariant {
            name: variant.name.clone(),
            line: 0,
            given: of_serde(&variant.given),
            fields: fields(&variant.fields),
        });
        Shape {
            file: String::new(),
            line: 0,
            name: self.name.clone(),
            path: String::new(),
            derives: Vec::new(),
            is_enum: self.is_enum,
            given: of_serde(&self.given),
            fields: fields(&self.fields),
            variants: variants.filter(|variant| !variant.given.skip()).collect(),
        }
    }

    fn find(&self, went: &str) -> Find {
        Find {
            file: self.file.clone(),
            line: self.line,
            lint: STORED.to_owned(),
            key: self.name.clone(),
            says: format!("the saved type `{}` {went}", self.name),
        }
    }
}

/// The attributes of a field or a variant.
trait Skips {
    /// Whether serde neither writes nor reads what has them.
    fn skip(&self) -> bool;
}

impl Skips for [Given] {
    fn skip(&self) -> bool {
        let mut words = self.iter().flat_map(|given| &given.within);
        words.any(|given| given.word == "skip")
    }
}
