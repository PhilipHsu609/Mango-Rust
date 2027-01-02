import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { titleByName } from '../helpers/catalog';

const sheet = (page: Page) => page.locator('#title-sheet');
const card = (page: Page, name: string) => page.locator('#titles').getByRole('link', { name });

test.describe('Library', () => {
  test('opens a title over the library and returns to the same place', async ({ page }) => {
    await page.goto('/library');
    await card(page, 'Tall Tales').click();
    await expect(sheet(page).getByRole('heading', { name: 'Tall Tales' })).toBeVisible();
    // Names are shortened to the work, with its keywords below.
    await expect(sheet(page).getByRole('listitem').filter({ hasText: 'Long' })).toContainText('無修正');
    const position = await page.evaluate(() => scrollY);
    expect(position).toBeGreaterThan(0);

    await sheet(page).getByRole('link', { name: 'Short' }).click();
    await expect(page).toHaveURL(/\/reader\//);
    await page.goBack();
    await expect(sheet(page).getByRole('heading', { name: 'Tall Tales' })).toBeVisible();
    await expect.poll(() => page.evaluate(() => scrollY)).toBe(position);

    await page.goBack();
    await expect(sheet(page)).toBeHidden();
    await expect(page).toHaveURL('/library');
  });

  test('closes the title with its button and with Escape', async ({ page }) => {
    await page.goto('/library');
    await card(page, 'Tall Tales').click();
    await sheet(page).getByRole('button', { name: 'Close' }).first().click();
    await expect(sheet(page)).toBeHidden();
    await expect(page).toHaveURL('/library');
    await card(page, 'Damaged').click();
    await expect(sheet(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(sheet(page)).toBeHidden();
    await expect(page).toHaveURL('/library');
  });

  test('shows the title tapped last when an earlier one answers late', async ({ page, user }) => {
    const { id } = await titleByName(user, 'Damaged');
    const late = Promise.withResolvers<void>();
    await page.route(`**/book/${id}/sheet`, async route => {
      await late.promise;
      await route.continue();
    });
    await page.goto('/library');
    await card(page, 'Damaged').click();
    await expect(page).toHaveURL(/#title=/);
    await card(page, 'Tall Tales').click();
    await expect(sheet(page).getByRole('heading', { name: 'Tall Tales' })).toBeVisible();
    const answered = page.waitForResponse(`**/book/${id}/sheet`);
    late.resolve();
    await (await answered).finished();
    await expect(sheet(page).getByRole('heading')).toHaveText('Tall Tales');
  });

  test('opens a title with one book in the reader', async ({ page }) => {
    await page.goto('/library');
    await card(page, 'Solo Work').click();
    await expect(page).toHaveURL(/\/reader\/.*\/1$/);
  });

  test('finds titles and books, and still shows them after reading one', async ({ page }) => {
    await page.goto('/library');
    const search = page.getByRole('searchbox');
    const status = page.locator('#search-status');
    await search.fill('filler 1');
    await expect(status).toHaveText('10 titles, 0 entries');
    await search.fill('WIDE');
    await expect(status).toHaveText('0 titles, 1 entry');
    await page.locator('#entry-results').getByRole('link', { name: 'Wide' }).click();
    await expect(page).toHaveURL(/\/reader\//);
    await page.goBack();
    await expect(search).toHaveValue('WIDE');
    await expect(status).toHaveText('0 titles, 1 entry');
    await search.fill('');
    await expect(card(page, 'Damaged')).toBeVisible();
    await expect(status).toBeHidden();
  });

  test('sorts, reverses, and keeps the order', async ({ page }) => {
    await page.goto('/library');
    const first = page.locator('#titles .card-name').first();
    const sortByName = async () => {
      await page.getByRole('button', { name: 'Sort' }).click();
      await page.getByRole('dialog', { name: 'Sort by' }).getByRole('link', { name: /^Name/ }).click();
    };
    await sortByName();
    await expect(first).toHaveText('Damaged');
    await sortByName();
    await expect(first).toHaveText('Tall Tales');
    await page.goto('/');
    await page.goto('/library');
    await expect(first).toHaveText('Tall Tales');
  });

  test('lists books by a keyword in their file names', async ({ page }) => {
    await page.goto('/tags');
    await page.getByRole('list', { name: 'From file names' }).getByRole('link', { name: '無修正 1' }).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('無修正');
    await expect(page.locator('#entries .card-name')).toHaveText(['Long']);
  });
});

test('Home offers a started book, which continues where it was left', async ({ page, user }) => {
  const { id, entries } = await titleByName(user, 'Tall Tales');
  await user.put(`/api/progress/${id}/7?eid=${entries[0].id}`);
  await page.goto('/');
  const started = page.getByRole('region', { name: 'Continue reading' }).getByRole('listitem');
  await expect(started).toHaveCount(1);
  await expect(started).toContainText('Page 7 of 30');
  await started.getByRole('link').click();
  await expect(page).toHaveURL(new RegExp(`/reader/${id}/${entries[0].id}/7$`));
});

test('A damaged book explains itself', async ({ page, user }) => {
  const { id } = await titleByName(user, 'Damaged');
  await page.goto(`/book/${id}`);
  await page.locator('#contents').getByRole('link', { name: 'Bad' }).click();
  await expect(page.getByRole('heading', { name: 'This entry cannot be opened' })).toBeVisible();
  await page.getByRole('link', { name: 'Go back' }).click();
  await expect(page).toHaveURL(`/book/${id}`);
});
