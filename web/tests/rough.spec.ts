import type { TestRun } from '../answers.js'
import { expect, test } from './open.js'

const at = (minutes: number) => new Date(Date.parse('2026-05-04T10:30:00Z') + minutes * 60_000).toISOString()
const run = (id: number, owner: string, repo: string, command: string, added: number, more: Partial<TestRun> = {}): TestRun =>
  ({ id, owner, repo, command, added: at(added), task: 'T-0001', started: null, ended: null, end: null, why: null, front: null, ...more })
const ended: TestRun[] = [
  run(38, 'dev-1', 'site', 'npm test', -21, { started: at(-19), ended: at(-6), end: 'passed' }),
  run(37, 'dev-2', 'site', 'npm test -- menu', -27, { started: at(-26), ended: at(-19), end: 'failed', task: 'T-0002' }),
  run(35, 'rev-1', 'tool', 'cargo test --workspace', -58, { started: at(-55), ended: at(-26), end: 'passed' }),
  run(36, 'dev-1', 'tool', 'cargo test --workspace', -52, { ended: at(-31), end: 'not_run', why: 'Its files changed before its turn.' }),
  run(34, 'dev-3', 'site', 'npm test', -75, { ended: at(-62), end: 'answered', why: 'Its commit passed there.', task: null }),
]
const full: TestRun[] = [
  run(39, 'dev-2', 'tool', 'cargo test --workspace', -18, { started: at(-6), task: 'T-0002' }),
  run(42, 'dev-1', 'site', 'npm test -- basket', -3, { front: 'The shop is down and this mends it.' }),
  run(40, 'rev-1', 'site', 'npm test', -14),
  run(41, 'dev-3', 'tool', 'cargo test --test prices', -9, { task: null }),
  ...ended,
]
for (const [name, runs] of [['full', full], ['empty', []], ['quiet', ended]] as const)
  test(`rough ${name}`, async ({ company, page }, info) => {
    await page.clock.setFixedTime('2026-05-04T10:30:00Z')
    company.answers['page.runs'] = { runs: [...runs] }
    await company.open('/#runs')
    await expect(page.getByRole('region', { name: 'Test runs' }).getByRole('heading').first()).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
    await page.screenshot({ path: `${process.env.SHOTS}/${name}-${info.project.name}.png`, fullPage: true })
  })
