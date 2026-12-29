import { defineConfig, devices } from '@playwright/test';

// Every test has a simulator of its own (streamer.ts), so they can run beside each other.
export default defineConfig({
  testDir: 'tests',
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  timeout: 30_000,
  expect: { timeout: 5_000 },
  reporter: [['list'], ['html', { open: 'never' }]],
  use: { trace: 'retain-on-failure' },
  projects: [
    { name: 'computer', use: { ...devices['Desktop Chrome'] } },
    // The WebKit of Playwright decodes neither picture nor sound the way wstack gives them, whatever a real iPhone does.
    { name: 'phone', use: { ...devices['iPhone 15'] }, testIgnore: 'live.spec.ts' },
    { name: 'phone-live', use: { ...devices['Pixel 7'] }, testMatch: 'live.spec.ts' },
    { name: 'tablet', use: { ...devices['Galaxy Tab S9'] } },
  ],
});
