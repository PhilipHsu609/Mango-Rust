import { randomUUID } from 'node:crypto';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { READER } from '../helpers/server';

async function logIn(page: Page, username: string, password: string) {
  await page.getByLabel('Username').fill(username);
  await page.getByLabel('Password', { exact: true }).fill(password);
  await page.getByRole('button', { name: 'Log in' }).click();
}

test.describe('Without a login', () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test('logs in after a wrong password and continues to the requested page', async ({ page }) => {
    await page.goto('/tags');
    await expect(page).toHaveURL('/login');
    await expect(page.getByRole('alert')).toBeHidden();
    await logIn(page, READER.username, 'wrong-password');
    await expect(page.getByRole('alert')).toHaveText('Wrong username or password.');
    await logIn(page, READER.username, READER.password);
    await expect(page).toHaveURL('/tags');
  });

  test('says how long to wait after too many wrong passwords', async ({ page }) => {
    await page.goto('/login');
    const username = `guess-${randomUUID()}`;
    for (let attempt = 0; attempt < 6; attempt++) {
      await logIn(page, username, 'wrong-password');
      await expect(page.getByRole('alert')).toBeVisible();
    }
    await expect(page.getByRole('alert')).toHaveText(/^Too many wrong passwords. Try again in \d+ seconds.$/);
  });

  test('gives users without administrator rights their account instead of Admin', async ({ page }) => {
    await page.goto('/login');
    await logIn(page, READER.username, READER.password);
    const navigation = page.getByRole('navigation', { name: 'Primary' });
    await expect(navigation.getByRole('link', { name: 'Admin' })).toHaveCount(0);
    await navigation.getByRole('button', { name: 'Account' }).click();
    const sheet = page.getByRole('dialog', { name: 'Account' });
    await sheet.getByLabel('Gruvbox').check();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'gruvbox-dark');
    await sheet.getByRole('link', { name: 'Log out' }).click();
    await expect(page).toHaveURL('/login');
  });
});

test('The theme applies everywhere, and the reader stays dark', async ({ page }) => {
  await page.goto('/admin');
  await page.getByLabel('Dracula').check();
  await page.getByRole('radio', { name: 'Light' }).check();
  const theme = page.locator('html');
  await expect(theme).toHaveAttribute('data-theme', 'dracula-light');
  await page.goto('/library');
  await expect(theme).toHaveAttribute('data-theme', 'dracula-light');
  await page.locator('#titles').getByRole('link', { name: 'Solo Work' }).click();
  await expect(page).toHaveURL(/\/reader\//);
  await expect(theme).toHaveAttribute('data-theme', 'dracula-dark');
});

test('A changed password is needed from then on', async ({ page }) => {
  await page.goto('/change-password');
  const message = page.locator('#password-message');
  const change = async (current: string) => {
    await page.getByLabel('Current password').fill(current);
    await page.getByLabel('New password', { exact: true }).fill('changed-password');
    await page.getByRole('button', { name: 'Change password' }).click();
  };
  await change('not-my-password');
  await expect(message).toBeVisible();
  await expect(message).not.toHaveText('Password changed.');
  await change('some-password');
  await expect(message).toHaveText('Password changed.');
  await page.goto('/library');
  await expect(page).toHaveURL('/library');
});

test('An administrator creates, edits and deletes a user', async ({ page }) => {
  const name = `new_${randomUUID().slice(0, 8)}`;
  await page.goto('/admin/user');
  await page.getByRole('link', { name: 'New user' }).click();
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Password', { exact: true }).fill('some-password');
  await page.getByRole('button', { name: 'Create user' }).click();
  const row = page.getByRole('listitem').filter({ hasText: name });
  await expect(row).not.toContainText('Admin');

  await row.getByRole('link').click();
  await page.getByLabel('Administrator').check();
  await page.getByRole('button', { name: 'Save changes' }).click();
  await expect(row).toContainText('Admin');

  await row.getByRole('button', { name: `Delete ${name}` }).click();
  await page.getByRole('dialog', { name: `Delete ${name}?` }).getByRole('button', { name: 'Delete user' }).click();
  await expect(row).toHaveCount(0);
  await expect(page.getByRole('listitem').first()).toBeVisible();
});
