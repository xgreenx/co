# Who does what

| position | card | reports to | works in flow steps | approves |
|---|---|---|---|---|
| **Owner** | — | — | says what is wanted | what costs money or goes live |
| **Manager** | `manager` | the owner | takes a task in, gives it out, merges | each merge |
| **Developer** | `developer` | manager | writes the change, reads it once more | its own work as finished |
| **Reviewer** | `reviewer` | manager | 8 reads a colleague's pull request | a pull request at one commit |

A position whose steps name step 8, the review, may take one with `co roles review`. A reviewer's verdict counts as a developer's.
