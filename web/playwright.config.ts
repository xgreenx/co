import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  forbidOnly: true,
  fullyParallel: true,
  reporter: 'list',
  projects: [
    // The laptop alone tests the space, with 3D drawn by the processor.
    { name: 'laptop', use: { ...devices['Desktop Chrome'], launchOptions: { args: ['--enable-unsafe-swiftshader'] } } },
    { name: 'android', testIgnore: 'space.spec.ts', use: { ...devices['Pixel 7'], colorScheme: 'dark' } },
    { name: 'iphone', testIgnore: 'space.spec.ts', use: { ...devices['iPhone 15'] } },
  ],
})
