//! The company's own paragraphs, `build/templates/`: what the staff cards, the briefs and the agent files say around
//! the values co fills in.

use std::{
    collections::BTreeSet,
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use co_core::{
    Build,
    IfThere as _,
    pattern,
};
use co_store::Template;
use regex::Regex;

use super::personality::PersonalityError;

/// The templates' folder, in the checkout.
const FOLDER: &str = "build/templates";
/// The templates of the agent files.
const AGENT_FILES: [&str; 2] = ["agent.md", "contractor.md"];
/// The folder of the checkout with the documents of the company.
const DOCUMENTS: &str = "docs/";

/// A markdown file that a template names, by its path from the checkout.
static MARKDOWN: LazyLock<Regex> = pattern!(r"`((?:[\w.-]+/)*[\w.-]+\.md)`");

/// A paragraph a card, a brief or an agent file carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// Its file, under the templates' folder.
    pub path: &'static str,
    /// The values co fills in there.
    pub blanks: &'static [&'static str],
}

impl Part {
    /// A standing member's card.
    pub const STANDING: Part = Part {
        path: "card/standing.md",
        blanks: &[
            "name",
            "role",
            "co",
            "read",
            "run",
            "load",
            "skills",
            "review",
            "tags",
            "components",
            "take",
            "idle",
            "stop",
            "code",
        ],
    };
    /// The card of a member whose role is a company brief.
    pub const CONTRACTOR: Part = Part {
        path: "card/contractor.md",
        blanks: &[
            "name", "role", "read", "run", "skills", "idle", "stop", "code",
        ],
    };
    /// How the member reads its role card.
    pub const READ: Part = Part {
        path: "card/read.md",
        blanks: &["card", "co", "pin", "name", "role", "how"],
    };
    /// Where a review's verdict goes.
    pub const REVIEW: Part = Part {
        path: "card/review.md",
        blanks: &["how"],
    };
    /// How a seat reviews, and which PRs take none.
    pub const SEAT: Part = Part {
        path: "card/seat.md",
        blanks: &["own", "typed"],
    };
    /// How a member takes a free row.
    pub const TAKE: Part = Part {
        path: "card/take.md",
        blanks: &["co"],
    };
    /// Which processes the member may stop.
    pub const STOP: Part = Part {
        path: "card/stop.md",
        blanks: &["co"],
    };
    /// What a member reads beside its card after a compaction.
    pub const COMPACTED: Part = Part {
        path: "card/compacted.md",
        blanks: &[],
    };
    /// The persona step of a member that works from the owner's text.
    pub const PERSONA: Part = Part {
        path: "card/persona.md",
        blanks: &["persona"],
    };
    /// The persona step of a member with a company brief.
    pub const ANGLE: Part = Part {
        path: "card/angle.md",
        blanks: &["persona"],
    };
    /// How an agent gets a product repository's playbook.
    pub const LOAD: Part = Part {
        path: "shared/load.md",
        blanks: &[],
    };
    /// How a Claude Code agent reads a skill.
    pub const SKILLS: Part = Part {
        path: "shared/skills.md",
        blanks: &[],
    };
    /// The lines each review finding ends with.
    pub const TAGS: Part = Part {
        path: "shared/tags.md",
        blanks: &[],
    };
    /// What every review lists beside its findings; `co verdict --findings` refuses typed fields without it.
    pub const COMPONENTS: Part = Part {
        path: "shared/components.md",
        blanks: &[],
    };
    /// How a seat in Claude Code reviews and records its verdict.
    pub const OWN_SESSION: Part = Part {
        path: "shared/own-session.md",
        blanks: &["co"],
    };
    /// What a member keeps of what it learned, where and how. Only a company whose prompts name `$keep` has it.
    pub const KEEP: Part = Part {
        path: "shared/keep.md",
        blanks: &[],
    };
    /// How a member reads code with `co code`. Only a company whose cards name `$code` has it.
    pub const CODE: Part = Part {
        path: "shared/code.md",
        blanks: &[],
    };
    /// The team lead's pass after every position's verdict at a head.
    pub const DECIDE: Part = Part {
        path: "brief/decide.md",
        blanks: &[],
    };
    /// Every part that each company has.
    pub const ALL: [Part; 16] = [
        Part::STANDING,
        Part::CONTRACTOR,
        Part::READ,
        Part::REVIEW,
        Part::SEAT,
        Part::TAKE,
        Part::STOP,
        Part::COMPACTED,
        Part::PERSONA,
        Part::ANGLE,
        Part::LOAD,
        Part::SKILLS,
        Part::TAGS,
        Part::COMPONENTS,
        Part::OWN_SESSION,
        Part::DECIDE,
    ];
}

/// A checkout's templates.
#[derive(Clone, Debug)]
pub struct Templates(PathBuf);

impl Templates {
    /// The templates of the checkout at `root`.
    pub fn under(root: &Path) -> Templates {
        Templates(root.join(FOLDER))
    }

    /// The templates of `build`.
    pub fn of(build: &Build) -> Templates {
        Templates(build.path().join("templates"))
    }

    /// The file `path` as written.
    pub fn read(&self, path: &str) -> Result<String, PersonalityError> {
        let path = self.0.join(path);
        fs::read_to_string(&path).map_err(PersonalityError::io(&path))
    }

    /// The whole file `path`, each of its blanks filled in: one that `values` lacks refuses.
    pub fn fill(
        &self,
        path: &str,
        values: &[(&str, &str)],
    ) -> Result<String, PersonalityError> {
        Template(&self.read(path)?)
            .substitute(values)
            .map_err(|e| PersonalityError::Pin(format!("{FOLDER}/{path}: {e}")))
    }

    /// `part` without its file's last line break, each of its blanks filled in: one that `values` lacks refuses.
    pub fn part(
        &self,
        part: Part,
        values: &[(&str, &str)],
    ) -> Result<String, PersonalityError> {
        let mut text = self.fill(part.path, values)?;
        if text.ends_with('\n') {
            text.pop();
        }
        Ok(text)
    }

    /// `part` for a reader that gets what there is: a file newer than this co keeps a blank co does not know as
    /// written, and one that cannot be read is no text, which the log names.
    pub fn shown(&self, part: Part, values: &[(&str, &str)]) -> Option<String> {
        match self.read(part.path) {
            Ok(text) => {
                let text = text.strip_suffix('\n').unwrap_or(&text);
                Some(Template(text).safe_substitute(values))
            }
            Err(error) => {
                tracing::warn!(part = part.path, %error, "a template is left out");
                None
            }
        }
    }

    /// What fills `$keep` in `text`: [`Part::KEEP`], which is read only where the text has a place for it.
    pub fn keep(&self, text: &str) -> Result<Option<String>, PersonalityError> {
        Template(text)
            .holds("keep")
            .then(|| self.part(Part::KEEP, &[]))
            .transpose()
    }

    /// Whether the card `part` has a place for [`Part::CODE`].
    pub fn names_code(&self, part: Part) -> bool {
        self.read(part.path)
            .is_ok_and(|text| Template(&text).holds("code"))
    }

    /// What the role `key` looks for in a review, `brief/lens/<key>.md`; no text for a role without the file.
    pub fn lens(&self, key: &str) -> Result<String, PersonalityError> {
        let path = self.0.join("brief").join("lens").join(format!("{key}.md"));
        let text = fs::read_to_string(&path)
            .if_there()
            .map_err(PersonalityError::io(&path))?;
        Ok(text.unwrap_or_default())
    }

    /// The documents that the agent files' templates name, there or not: every session reads them at its start.
    pub fn documents(&self) -> BTreeSet<String> {
        let mut named: BTreeSet<String> = AGENT_FILES
            .into_iter()
            .flat_map(|file| self.names(file))
            .collect();
        named.retain(|file| file.starts_with(DOCUMENTS));
        named
    }

    /// The markdown files that the template `path` names, there or not; none where it does not read.
    pub fn names(&self, path: &str) -> BTreeSet<String> {
        let text = self.read(path).unwrap_or_default();
        let named = MARKDOWN.captures_iter(&text);
        named.map(|found| found[1].to_owned()).collect()
    }

    /// Why a part cannot be filled in: its file is missing, or has a blank co does not know.
    pub fn check(&self) -> Vec<String> {
        let cards = [Part::STANDING, Part::CONTRACTOR];
        let code = cards.into_iter().any(|card| self.names_code(card));
        Part::ALL
            .iter()
            .chain(code.then_some(&Part::CODE))
            .filter_map(|part| {
                let values: Vec<(&str, &str)> =
                    part.blanks.iter().map(|blank| (*blank, "")).collect();
                self.part(*part, &values).err().map(|e| e.to_string())
            })
            .collect()
    }
}
