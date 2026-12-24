import type { Page } from '@playwright/test'
import type { DiskRun, DockerMachine } from '../answers.js'
import { sample } from './answers.js'
import { type Company, expect, test } from './open.js'

const view = (page: Page) => page.getByRole('region', { name: 'Disk' })
const button = (page: Page, name: string | RegExp) => view(page).getByRole('button', { name })
const look = (company: Company) => company.answers['disk.look']!
const run: DiskRun = { began: '2026-05-04T10:01:00Z', ended: null, free_before: 61_203_283_968, free_after: null, went: [], stays: [] }

test('each kind says what goes and what stays, and where less may come back', async ({ company, page }, info) => {
  await company.open('/#disk')
  await expect(view(page).getByRole('heading').first()).toHaveText('61 GB free')
  await expect(button(page, 'Free up to 69 GB')).toBeEnabled()
  const packages = view(page).getByRole('checkbox', { name: 'Installed packages up to 12 GB' })
  await packages.uncheck()
  await expect(button(page, 'Free 56 GB')).toBeEnabled()
  await view(page).getByText('What goes: 2').click()
  await expect(view(page)).toContainText('work/site/target 40 GB')
  await view(page).getByText('What stays: 1').click()
  await expect(view(page)).toContainText('work/calendar/target: a build runs in it')
  await expect(view(page)).toContainText('Containers and volumes hold data and always stay.')
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('disk.png'), fullPage: true })
})

test('one press deletes, and only the kinds that are ticked', async ({ company, page }, info) => {
  company.press = () => {
    Object.assign(look(company), { freeing: run.began, run })
    return { freeing: run.began }
  }
  await company.open('/#disk')
  await view(page).getByRole('checkbox', { name: 'Downloaded packages' }).uncheck()
  await view(page).getByRole('checkbox', { name: 'Installed packages' }).uncheck()
  await expect(view(page)).toContainText('One press deletes build folders (2).')
  await button(page, 'Free 52 GB').dblclick()
  await expect(view(page)).toContainText('It deletes since')
  await expect(button(page, 'It runs')).toBeDisabled()
  Object.assign(look(company), { freeing: null, run: { ...run, ended: '2026-05-04T10:04:00Z', free_after: 113_000_000_000 } })
  company.move('disk')
  await expect(view(page)).toContainText('Done, ')
  await page.screenshot({ path: info.outputPath('disk-runs.png') })
  expect(company.sent).toEqual([{ send: 'free_disk', marks: [sample()['disk.look']!.kinds[0]!.mark] }])
})

test('a run that ended says what went, what stayed and how much is free', async ({ company, page }) => {
  look(company).run = {
    ...run,
    ended: '2026-05-04T10:04:00Z',
    free_after: 110_000_000_000,
    went: [{ kind: 'builds', things: 1, bytes: 40_000_000_000 }],
    stays: [{ kind: 'builds', name: 'work/timetable/target', why: 'cargo has a file open in it' }],
    docker: { bytes: 9_000_000_000 },
  }
  await company.open('/#disk')
  await expect(view(page)).toContainText('Gone: Build folders, 40 GB. Docker gave 9 GB back to the Mac. Free space went from 61 GB to 110 GB.')
  await view(page).getByText('1 stayed').click()
  await expect(view(page)).toContainText('work/timetable/target cargo has a file open in it')
  look(company).run!.docker = { nothing: 'it does not run' }
  company.move('disk')
  await expect(view(page)).toContainText('Docker gave nothing back to the Mac: it does not run.')
})

test('a run that was cut off or came to nothing says so, and the next can begin', async ({ company, page }) => {
  look(company).run = { ...run, went: [{ kind: 'caches', things: 1, bytes: 4_300_000_000 }, { kind: 'packages', things: 1, bytes: 12_400_000_000 }] }
  await company.open('/#disk')
  await expect(view(page)).toContainText('Cut off, begun ')
  await expect(view(page)).toContainText('Gone: Downloaded packages, 4.3 GB; Installed packages, up to 12 GB.')
  await expect(button(page, /^Free up to 69 GB/)).toBeEnabled()
  Object.assign(look(company), { run: null, run_failed: 'the list of open files gave no answer' })
  company.move('disk')
  await expect(view(page)).toContainText('The last run came to nothing: the list of open files gave no answer.')
  await expect(button(page, /^Free up to 69 GB/)).toBeEnabled()
})

test('a run that ends before its press is answered is shown as ended', async ({ company, page }) => {
  let answer = () => {}
  company.press = () => new Promise((resolve) => (answer = () => resolve({ freeing: run.began })))
  await company.open('/#disk')
  await button(page, /^Free up to 69 GB/).click()
  await expect.poll(() => company.sent).toHaveLength(1)
  look(company).run = { ...run, ended: '2026-05-04T10:04:00Z', free_after: 113_000_000_000 }
  company.move('disk')
  await expect(view(page)).toContainText('Done, ')
  answer()
  await expect(button(page, 'It runs')).toHaveCount(0)
  await expect(view(page)).toContainText('Done, ')
})

test('a look that came to nothing is told beside the last good one', async ({ company, page }) => {
  look(company).failed = 'git gave no answer'
  await company.open('/#disk')
  await expect(view(page)).toContainText('The newest look came to nothing: git gave no answer.')
  await expect(button(page, /^Free up to 69 GB/)).toBeEnabled()
  Object.assign(look(company), { looked_at: null, kinds: [] })
  company.move('disk')
  await expect(view(page).getByRole('heading')).toHaveCount(0)
  await expect(view(page)).toContainText('The newest look came to nothing: git gave no answer.')
  await expect(button(page, 'Look again')).toBeEnabled()
})

test('before the first look the view says so', async ({ company, page }) => {
  Object.assign(look(company), { looked_at: null, looking: true, free: 0, kinds: [] })
  await company.open('/#disk')
  await expect(view(page)).toHaveText('Measuring the disk for the first time. That takes minutes.')
  company.answers['disk.look']!.looking = false
  company.move('disk')
  await expect(view(page)).toContainText('Nobody has measured the disk yet.')
  await expect(button(page, 'Look again')).toBeEnabled()
})

test('a refusal and a lost answer are told, and nothing is sent twice', async ({ company, page }) => {
  company.press = () => ({ refused: 'a folder more than you saw would go. Look again.' })
  await company.open('/#disk')
  const press = () => button(page, /^Free up to 69 GB/).click()
  await press()
  await expect(view(page)).toContainText('Nothing was deleted: a folder more than you saw would go.')
  company.press = () => undefined
  await press()
  await expect(view(page)).toContainText('It may have begun: look again before you press once more.')
  expect(company.sent).toHaveLength(2)
})

test('the disk is measured when its view opens and when it is asked again', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  expect(company.reads()).not.toContain('disk.look')
  await page.getByRole('link', { name: 'Disk' }).click()
  await expect(view(page).getByRole('heading').first()).toHaveText('61 GB free')
  company.reads()
  company.move('waits')
  await expect.poll(() => company.reads()).toEqual(['page.waits'])
  look(company).looking = true
  await button(page, 'Look again').click()
  await expect(view(page)).toContainText('a new look is on its way')
  expect(company.queries['disk.look']).toBe('?again=true')
  await expect(button(page, 'Look again')).toBeDisabled()
  Object.assign(look(company), { looking: false, free: 70_000_000_000 })
  company.move('disk')
  await expect(view(page).getByRole('heading').first()).toHaveText('70 GB free')
  look(company).docker_off = true
  await button(page, 'Look again').click()
  await expect(view(page)).toContainText('Docker gave no answer. Nobody knows what its containers use, so every folder stays.')
  Object.assign(look(company), { docker_off: false, by_settings: true })
  await button(page, 'Look again').click()
  await expect(view(page)).toContainText('Docker is off. A folder that its containers can see once it is on stays')
  delete company.answers['disk.look']
  await button(page, 'Look again').click()
  await expect(page.locator('#lost')).toContainText('No answer for the disk.')
  await expect(view(page)).toContainText('Docker is off.')
})

test('a disk without an answer says so', async ({ company, page }) => {
  delete company.answers['disk.look']
  await company.open('/#disk')
  await expect(view(page)).toContainText('The disk has no answer now.')
})

const machine: DockerMachine = { power: 'off', on_since: null, holds: [], off_at: null, refused: null, cores: 4, memory_gib: 8, minutes: 30 }

test('the machine of Docker says who holds it, and the owner holds it too', async ({ company, page }, info) => {
  look(company).docker = machine
  await company.open('/#disk')
  await expect(view(page).getByRole('heading', { name: 'Docker is off' })).toBeVisible()
  await expect(view(page)).toContainText('4 cores and 8 GB of memory')
  await expect(button(page, 'I need it no more')).toHaveCount(0)

  company.press = () => {
    look(company).docker = { ...machine, power: 'starting', holds: [{ by: null, because: null, until: '2026-05-04T10:30:00Z' }] }
    return { docker: 'hold' }
  }
  await button(page, 'Start it for 30 minutes').dblclick()
  await expect(view(page).getByRole('heading', { name: 'Docker starts' })).toBeVisible()
  await expect(button(page, 'Hold it 30 minutes from now')).toBeDisabled()

  const holds = [...look(company).docker!.holds, { by: { name: 'ada', task: 'T-0001' }, because: 'the tests', until: '2026-05-04T10:20:00Z' }, { by: { name: 'joe', task: null }, because: null, until: '2026-05-04T10:25:00Z' }]
  look(company).docker = { ...machine, power: 'on', on_since: '2026-05-04T10:00:00Z', holds }
  company.move('disk')
  await expect(view(page).getByRole('listitem').filter({ hasText: 'ada for T-0001, until ' })).toContainText(': the tests')
  await expect(view(page).getByRole('listitem').filter({ hasText: 'joe, until ' })).toBeVisible()
  await expect(view(page).getByRole('listitem').filter({ hasText: 'You, until ' })).toBeVisible()
  await page.screenshot({ path: info.outputPath('docker.png'), fullPage: true })

  company.press = () => ({ refused: 'its keeper has ended' })
  await button(page, 'I need it no more').click()
  await expect(view(page)).toContainText('Nothing changed: its keeper has ended')
  expect(company.sent).toEqual([{ send: 'docker', wish: 'hold' }, { send: 'docker', wish: 'done' }])
})

// Break: end the note in docker.js at each newer answer, or once anything about the machine changes.
test('a start that failed and a machine that nobody holds are told', async ({ company, page }) => {
  look(company).docker = { ...machine, refused: 'Docker does not answer' }
  await company.open('/#disk')
  await expect(view(page)).toContainText('Your last wish came to nothing: Docker does not answer')
  look(company).docker = { ...machine, power: 'on', off_at: '2026-05-04T10:35:00Z' }
  company.move('disk')
  await expect(view(page)).toContainText('Nobody holds it: it goes off at ')
  await expect(button(page, 'Hold it for 30 minutes')).toBeEnabled()

  company.press = () => undefined
  await button(page, 'Hold it for 30 minutes').click()
  // Another's hold says nothing of the owner's press.
  look(company).docker = { ...machine, power: 'on', holds: [{ by: { name: 'Mason', task: null }, because: null, until: '2026-05-04T10:20:00Z' }] }
  company.move('disk')
  await expect(view(page).getByRole('listitem').filter({ hasText: 'Mason, until ' })).toBeVisible()
  await expect(view(page)).toContainText('No answer came.')
  look(company).docker = { ...machine, power: 'on', holds: [{ by: null, because: null, until: '2026-05-04T10:30:00Z' }] }
  company.move('disk')
  await expect(view(page).getByRole('listitem').filter({ hasText: 'You, until ' })).toBeVisible()
  await expect(view(page)).not.toContainText('No answer came.')
})
