import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  forbidOnly: true,
  fullyParallel: true,
  // One for each processor; by itself Playwright takes half of them.
  workers: '100%',
  reporter: 'list',
  projects: [
    // Desktop Chrome alone tests the space, with 3D drawn by the processor.
    { name: 'laptop', use: { ...devices['Desktop Chrome'], launchOptions: { args: ['--enable-unsafe-swiftshader'] } } },
    { name: 'safari', testIgnore: 'space.spec.ts', use: { ...devices['Desktop Safari'] } },
    { name: 'android', testIgnore: 'space.spec.ts', use: { ...devices['Pixel 7'], colorScheme: 'dark' } },
  ],
})
