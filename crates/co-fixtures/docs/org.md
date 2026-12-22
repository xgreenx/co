# Sample organisation

A made-up company of a shop's size: who holds which position, and whom each answers to.

| position | card | reports to | works in flow steps | approves |
|---|---|---|---|---|
| **Owner** (founder) | — | — | 4 answers, 11 the last word | what goes live |
| **Manager** (front desk) | `project-manager` | the owner | 1 new work, 2 who does it, 11 stuck work | who does a task |
| **Team lead** (one a team) | `feature-lead` | manager | 3 first look, 5 the plan, 9 fixes | its team's merges |
| **Architect** | `architect` | manager | 2 the route, 3 drawings, 8 reading the drawings' code | drawings |
| **Developer** | `developer`, and `reviewer` when reading a colleague's | team lead | 6 building, 7 reading its own, 8 reading a colleague's | its own work as finished |
| **Code owner** (one a repository) | `code-owner` | manager | 8 what enters its repository | what enters its repository |
| **Security auditor** | `security-auditor` | manager | 2 the route, 8 locks and doors | locks and doors |
| **Performance engineer** | `performance-engineer` | manager | 8 slow places | slow places |
| **Release operator** | `release-operator` | manager | 8 what ships, 10 shipping | shipping |
| **On-call** | `infra-oncall` | manager | alarms, day and night | looking, not touching |
| **Process contractor** | `process-contractor`, a company brief | manager | none: once a week | nothing |
| **Assistant** | `assistant`, a company brief | manager | none: small questions | nothing |
| **Red team** | `red-team`, a company brief | team lead | 3 and 8: one trial at a time | nothing |
