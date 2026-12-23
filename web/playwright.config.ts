import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  forbidOnly: true,
  fullyParallel: true,
  reporter: 'list',
  projects: [
    { name: 'laptop', use: { ...devices['Desktop Chrome'] } },
    { name: 'safari', use: { ...devices['Desktop Safari'] } },
    { name: 'android', use: { ...devices['Pixel 7'], colorScheme: 'dark' } },
  ],
})
