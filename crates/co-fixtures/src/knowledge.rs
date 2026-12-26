//! A product's code, the playbook that quotes it, and both in the folders a command reads them from.

use std::{
    error::Error,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use crate::{
    Prepared,
    Suite,
    github::Repo as _,
};

/// The product's `src/lib.rs`.
pub const LIB: &str = include_str!("../tests/fixtures/knowledge/lib.rs.txt");
/// The product's `README.md`.
pub const README: &str = "# Station\n\nAll report books open by a red ribbon; numbers are refused with a 400.\n";
/// The product's playbook, whose quotes [`LIB`] holds.
pub const BOOK: &str = include_str!("../tests/fixtures/knowledge/playbook.md");
/// The playbook of a second product, `acme/gateway`, which nothing of [`BOOK`] names.
pub const GATEWAY_BOOK: &str = "# acme/gateway\n\nServes the gateway.\n\n## Style\n\n- **Quiet:** no logs [LT-15].\n";

/// A clone of `acme/station` with one commit and no origin, beside an empty knowledge repository.
#[derive(Debug)]
pub struct Shelf {
    suite: Suite,
}

impl Shelf {
    /// Both, in a folder that goes with the shelf.
    pub fn open() -> Result<Shelf, Box<dyn Error>> {
        static STATION: Prepared = Prepared::new("station", |product| {
            product.init("main");
            fs::create_dir(product.join("src"))?;
            fs::write(product.join("src/lib.rs"), LIB)?;
            fs::write(product.join("README.md"), README)?;
            product.commit_all("init");
            Ok(())
        });
        let shelf = Shelf {
            suite: Suite::open()?,
        };
        STATION.copy(&shelf.product())?;
        shelf.root().init("main");
        Ok(shelf)
    }

    /// The folder that holds both.
    pub fn base(&self) -> &Path {
        self.suite.root()
    }

    /// The clone of `acme/station`.
    pub fn product(&self) -> PathBuf {
        self.base().join("station")
    }

    /// The knowledge repository.
    pub fn root(&self) -> PathBuf {
        self.base().join("knowledge")
    }

    /// Writes `text` as the playbook of `repo`.
    pub fn page(&self, text: &str, repo: &str) -> io::Result<()> {
        let folder = self.root().join("repos").join(repo);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("playbook.md"), text)
    }
}
