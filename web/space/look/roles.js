// Which creature stands for a role.

export const CREATURE = new Map([
  ['manager', 'crown'],
  ['team-lead', 'shell'],
  ['developer', 'dart'],
  ['reviewer', 'eye'],
  ['architect', 'ray'],
  ['security-auditor', 'sting'],
  ['performance-engineer', 'needle'],
  ['release-operator', 'carrier'],
  ['code-owner', 'bell'],
])
/** The one for any other role, and for a member without one. */
export const ANY = 'moth'
