//! What a second person reads before they say whether an older decision of the owner's settles a difference.

use std::fmt;

use co_core::company::OWNER;
use co_ledger::decisions::{
    Case,
    Decision,
    Proof,
    Quoted as Place,
    Texts,
};

use crate::cmd::word::Quoted;

/// The texts of a difference that an older decision is said to settle, each in whole, with the commands that answer.
pub(crate) struct CaseTold<'c, 'l> {
    /// The texts.
    pub(crate) case: &'c Case<'l>,
    /// The differences from the same order that the owner said no to, each as its reader may have it; none where nobody tells.
    pub(crate) refused: Option<&'c [String]>,
}

impl CaseTold<'_, '_> {
    /// `decision`'s words in whole as `texts` has them, with the question that they answer and how sure it is that the owner typed them.
    fn words(
        f: &mut fmt::Formatter<'_>,
        decision: &Decision,
        (texts, proof): (&Texts, Proof),
    ) -> fmt::Result {
        if let Some(question) = &texts.question {
            writeln!(f, "What we asked, not {OWNER}'s words:")?;
            write!(f, "{}", Quoted(question))?;
        }
        let (id, said) = (decision.id, decision.said.short());
        writeln!(f, "{OWNER} in {id}, {said}, {proof}:")?;
        write!(f, "{}", Quoted(&texts.text))?;
        match &texts.kept_by {
            Some(_) => writeln!(f, "{texts}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for CaseTold<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Case {
            difference,
            before,
            older,
            order,
            older_texts,
            order_texts,
            older_proof,
            order_proof,
            quoted,
            later,
        } = self.case;
        let id = difference.id;
        writeln!(
            f,
            "{id} waits for your word: do older words of {OWNER}'s settle it, so that {OWNER} is not asked again?\n{difference}\n\n\
             The newer words, in whole."
        )?;
        Self::words(f, order, (order_texts, *order_proof))?;
        writeln!(f, "\nThe older ones, in whole.")?;
        // A word from the page holds its question in its own sentence.
        if older_texts.question.is_none() && older.word.is_none() {
            writeln!(
                f,
                "No question of ours is kept with them: where they only answer one, as a yes does, that is a doubt."
            )?;
        }
        Self::words(f, older, (older_texts, *older_proof))?;
        match quoted {
            Ok(Place::Own) => {}
            Ok(Place::Beside) => writeln!(
                f,
                "“{}” stands there in no decision's own words.",
                before.words
            )?,
            Err(why) => writeln!(f, "No word of yours makes it count now: {why}.")?,
        }
        match self.refused {
            None => writeln!(
                f,
                "\nWhether {OWNER} said no to another difference from these words is not known now."
            )?,
            Some([]) => {}
            Some(refused) => {
                writeln!(
                    f,
                    "\n{OWNER} said no to these from the same words. Older words that say yes to the same thing are a doubt."
                )?;
                for one in refused {
                    writeln!(f, "- {one}")?;
                }
            }
        }
        if !later.is_empty() {
            writeln!(
                f,
                "\nWords from the same day on that are nearest to the subject. One that speaks against the older ones is a doubt, also where nobody recorded that \
                 it replaces them."
            )?;
        }
        for (one, texts) in later {
            write!(f, "{}, {}:", one.id, one.said.short())?;
            match &texts.kept_by {
                Some(task) => writeln!(f, " it stays with the members of {task}.")?,
                None => write!(f, "\n{}", Quoted(&texts.words))?,
            }
        }
        writeln!(
            f,
            "\nThey fit, for the same subject and the same work: `co decision confirm {id}`. In doubt: `co decision confirm {id} \
             --doubt \"<why>\"`, and {OWNER} is asked."
        )
    }
}
