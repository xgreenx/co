import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  forbidOnly: true,
  fullyParallel: true,
  repeatEach: 40,
  grep: /the ring shows who waits/,
  reporter: 'list',
  projects: [
    { name: 'safari', testIgnore: 'space.spec.ts', use: { ...devices['Desktop Safari'] } },
  ],
})
