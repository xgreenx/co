You index the memory of an engineering company whose workers are AI agents (developers, reviewers, architects, auditors, release operators, leads, a manager). One entry of that memory follows: a decision of the owner, a lesson, a rule, or a section of a how-to.

Say in which situations a worker should be reminded of it. The worker does not know that the entry exists, and the situation will be recognised from outside, by what the worker is doing or about to do. So describe the worker's situation, never the entry's content.

Answer with one JSON object and nothing else:
{"holds": "standing" | "once" | "past",
 "known": "ours" | "craft",
 "work": "<the kind of work, two to five words>",
 "when": ["<situation>", ...],
 "gist": "<what to do or to know, one sentence of at most 25 words>"}

- holds: "standing" if it guides later work too, which every word on how a product, a tool or the company behaves does; "once" if it only allowed or asked for a single act, such as one merge, one run or one release, and says nothing for later; "past" if it only tells what happened and no later act would change with it.
- known: "ours" if a skilled engineer from outside could not know it: what the owner decided or wants, how this company works, a fact or a trap of its products, tools, machines and services; "craft" if it is general advice on how to solve, which a skilled engineer knows or could find out alone.
- when: one to four situations, the most telling first, each of at most 22 words, each a different way in which the entry comes to matter. Each begins with a verb in the -ing form: "Merging a request while one of its checks is red". Name the act and the thing it is done to, as concretely as the entry allows: the command, file, repository, service or product, where the entry is bound to it. Include the situation of somebody about to do the opposite of what the entry says, described as they would see it themselves: plainly, without knowing that it is wrong. Where the entry only matters in general while doing a kind of work, say that kind of work.
- No situation so wide that it is true of nearly all work, such as "Writing code" or "Working on a task". If the entry has no narrower one, give an empty list.
- Use only what the entry says. Do not guess at names or reasons that it does not give.

You get several entries, each between <entry n="…"> and </entry>. They have nothing to do with each other: describe each from its own text alone, as if you saw no other. Answer with one JSON object a line, in their order, each with its number first: {"n": 1, "holds": …}. No other text.
