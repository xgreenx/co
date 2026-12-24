import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  forbidOnly: true,
  fullyParallel: true,
  // One for each processor; by itself Playwright takes half of them.
  workers: '100%',
  reporter: 'list',
  projects: [
    // 3D is drawn by the processor here, so a phone's bigger picture stays out.
    { name: 'laptop', use: { ...devices['Desktop Chrome'], launchOptions: { args: ['--enable-unsafe-swiftshader'] } } },
    // WebKit draws it too slowly there for many turns of the wheel in one go.
    { name: 'safari', grepInvert: /the wheel/, use: { ...devices['Desktop Safari'] } },
    { name: 'android', testIgnore: 'space.spec.ts', use: { ...devices['Pixel 7'], colorScheme: 'dark' } },
  ],
})
