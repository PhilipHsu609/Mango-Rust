import { expect, test as base } from '../fixtures';

export { expect, signIn } from '../fixtures';

export const test = base.extend({
  // The browser is logged in as `user`.
  storageState: async ({ user }, use) => use(await user.storageState()),
  // Errors in the scripts fail every browser test, whatever it looks at.
  page: async ({ page }, use) => {
    const errors: Error[] = [];
    page.on('pageerror', error => errors.push(error));
    await use(page);
    expect(errors).toEqual([]);
  },
});
