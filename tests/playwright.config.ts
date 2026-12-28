import { defineConfig, devices } from '@playwright/test';
import type { Options } from './fixtures';
import { books } from './helpers/library';

export default defineConfig<object, Options>({
  forbidOnly: !!process.env.CI,
  workers: process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [['list'], ['github'], ['html', { open: 'never' }]] : 'list',
  use: {
    trace: 'retain-on-failure',
    // Clicks during the fade between two pages get lost, and tests are faster than people.
    contextOptions: { reducedMotion: 'reduce' },
  },
  projects: [
    { name: 'api', testDir: 'api' },
    {
      name: 'desktop',
      testDir: 'ui',
      testIgnore: 'iphone/**',
      use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 }, serverOptions: { library: books } },
    },
    {
      name: 'iphone',
      testDir: 'ui',
      testIgnore: 'desktop/**',
      use: { ...devices['iPhone 15'], serverOptions: { library: books } },
    },
  ],
});
