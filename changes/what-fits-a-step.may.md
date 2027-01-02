- **The daemon finds the memories that fit a member's step.** For whom `co memory on` names, a program reads beside the work what the
  member may read, and hands over what bears on the step. It is off until `[looks]` in
  `build/memory.toml` turns a way on and gives the day its dollars:
  - `situations = true` holds the words of the step against the situations of each text, and a small model sifts the nearest twenty.
    It needs `describes = true`.
  - `sentences = true` has a small model say in sentences what the member is doing and comes to next, and looks for the texts whose
    situations are nearest to these. Three more questions leave those that change the work. It needs `describes = true` too.
  - `reader = true` has three small models read the short form of every text.
  - `clean = true` has the looks search the members' notes alone, and no decision, text of the company or skill. A note whose source
    is a decision is found no more once that is replaced, ended by hand or past its last day. One that the judge of finished
    decisions wrote is found until its decision is replaced.
  - A note whose source is a decision that stays with the members of a closed task stays with them too, here and in
    `co memory near`.
  - `dollars_a_day` is the most that the looks of a UTC day may cost; without it none begins. A look that is cut off counts as all
    that it might have cost.
  - `writer = "<model>"` names the model that reads what the ways named, six texts at the most, and keeps what bears, or nothing.
    What a page, an issue or a tool's output claims never makes it leave a text out. Without it nobody judges, and the best three
    are handed over.
  - A decision for a repository or a project, and a note for some repositories, are left out before the search where the step, or one
    of the sixteen before it, names other repositories alone: by a file, a link or `owner/name`. The repository of the folder that
    the work stands in counts beside these. A prompt that names none tells nothing. Where either side is not known, the text stays;
    the program that a command runs, a repository that no text names, and the company's own by itself, tell nothing.
  - What the reader has in view or is about to get does not come up again, nor what the writer read for it within its last twenty
    calls. One that it gave more than the two lowest grades comes up again once the step is of another kind, and one of the highest
    grade that the reader did not get comes up at the next step. A prompt ends all of this rest, and at
    the words that end a turn and at a review nothing rests that was read at a call.
  - The judge also reads the passages nearest to these texts of what the conversation was started with: its system prompt, with the
    card of a role, and its files of instructions. A text that says nothing beyond them is left out, unless the step goes against it.
    One that is left out rests like one of the second-highest grade, so a step of the same kind that goes against it within these
    twenty calls does not bring it up. Of a line of more than 3,000 characters the rest is not read.
  - The member reads the store's own words: for whom they hold, what ends them, the line that bears on the step where a model
    judged, and the rest.
  - Above them, on a line of its own, stands the judge's sentence on what they mean for the step, called a model's reading that
    permits nothing. It is left out where it has several lines or more than 600 characters, where the line that proves it is
    none of the words that decide, or where the stored words lack a piece that it has in backticks or a word of it that is no plain
    prose, such as a link, a file, an option, an address or an id.
  - `memory-looks.jsonl` tells for each look what each way named, what was left out as said at the start, how it ended, its
    dollars and its milliseconds. It also tells the grade of each text that the writer read, also of one that was left
    out so, which of the named ones rested from an earlier look, and how many texts hold for other repositories. A
    look for which the day had no dollars left ends as `spent`. Of a part that failed it names the cause in one word, such as
    `sign-in` or `model`.
    Of each judge's sentence it tells whether it was `said`, or by which bound it was left out, and none of its words.
  - `co usage` counts each question to a model among the jobs of the member whose step it was. One that was ended before it told its
    cost is not in that count; the log and the day's dollars take it for the most that it might have cost.
