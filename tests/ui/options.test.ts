import { randomUUID } from 'node:crypto';
import { access } from 'node:fs/promises';
import { join } from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, test as base } from './fixtures';
import { type CatalogTitle, titleByName } from '../helpers/catalog';
import { png, writeArchive } from '../helpers/library';

/** A title of this test only, with the books One, Two and Three, open in the browser. */
const test = base.extend<{ title: CatalogTitle; files: (name: string) => string }>({
  title: async ({ page, server, admin }, use) => {
    const name = `Options ${randomUUID().slice(0, 8)}`;
    for (const book of ['One', 'Two', 'Three']) await writeArchive(join(server.libraryPath, name, `${book}.zip`), [png(80, 120), png(80, 120)]);
    await admin.post('/api/admin/scan');
    const title = await titleByName(admin, name);
    await page.goto(`/book/${title.id}`);
    await use(title);
  },
  files: ({ server, title }, use) => use(name => join(server.libraryPath, title.title, `${name}.zip`)),
});

const card = (page: Page, name: string) => page.locator('#contents').getByRole('listitem').filter({ has: page.getByRole('link', { name, exact: true }).or(page.getByText(name, { exact: true })) });
const options = async (page: Page, name: string): Promise<Locator> => {
  await page.getByRole('button', { name }).click();
  return page.locator('#options-sheet');
};
const exists = (file: string) => access(file).then(() => true, () => false);

test.describe('Options', () => {
  test('marks a book as read and unread', async ({ page, title }) => {
    await (await options(page, 'Options for Two')).getByRole('button', { name: 'Mark as read' }).click();
    await expect(page.locator('.cover-check')).toHaveCount(1);
    await expect(page.getByText('3 entries · 1 read')).toBeVisible();
    await (await options(page, 'Options for Two')).getByRole('button', { name: 'Mark as unread' }).click();
    await expect(page.locator('.cover-check')).toHaveCount(0);
    expect(title.entries).toHaveLength(3);
  });

  test('renames a book and goes back to the file name', async ({ page, title }) => {
    const names = page.locator('#contents .card-name');
    await expect(names).toHaveCount(title.entries.length);
    let sheet = await options(page, 'Options for One');
    await sheet.getByRole('button', { name: 'Edit name or cover' }).click();
    await sheet.getByLabel('Name', { exact: true }).fill('A "new" <name>');
    await sheet.getByRole('button', { name: 'Save changes' }).click();
    await expect(names.filter({ hasText: 'A "new" <name>' })).toBeVisible();

    sheet = await options(page, 'Options for A "new"');
    await sheet.getByRole('button', { name: 'Edit name or cover' }).click();
    await sheet.getByLabel('Name', { exact: true }).fill('');
    await sheet.getByRole('button', { name: 'Save changes' }).click();
    await expect(names.filter({ hasText: 'One' })).toBeVisible();
  });

  test('adds and removes a tag with special characters', async ({ page, title }) => {
    let sheet = await options(page, 'Title options');
    await sheet.getByRole('button', { name: 'Edit tags' }).click();
    await sheet.getByLabel('New tag').fill('a/b & 旅?');
    await sheet.getByRole('button', { name: 'Add' }).click();
    await page.getByRole('list', { name: 'Tags' }).getByRole('link', { name: 'a/b & 旅?' }).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('a/b & 旅?');
    await expect(page.locator('#titles')).toContainText(title.title);

    await page.goto(`/book/${title.id}`);
    sheet = await options(page, 'Title options');
    await sheet.getByRole('button', { name: 'Edit tags' }).click();
    await sheet.getByRole('button', { name: 'Remove tag a/b & 旅?' }).click();
    await expect(page.getByRole('list', { name: 'Tags' })).toHaveCount(0);
  });

  test('marks several chosen books as read', async ({ page, title }) => {
    await (await options(page, 'Title options')).getByRole('button', { name: 'Select entries' }).click();
    const link = (name: string) => page.locator('#contents').getByRole('link', { name });
    await link('One').click();
    await link('Two').click();
    await link('Three').click();
    await link('Three').click();
    await expect(page.locator('#select-count')).toHaveText('2 selected');
    await expect(page).toHaveURL(`/book/${title.id}`);
    await page.locator('#select-bar').getByRole('button', { name: 'Read', exact: true }).click();
    await expect(page.locator('.cover-check')).toHaveCount(2);
  });

  test('deletes the file of a book after asking', async ({ page, files }) => {
    let sheet = await options(page, 'Options for Two');
    await sheet.getByRole('button', { name: 'Delete file…' }).click();
    await sheet.getByRole('button', { name: 'Keep' }).click();
    await expect(sheet.getByRole('button', { name: 'Download' }).or(sheet.getByRole('link', { name: 'Download' }))).toBeVisible();
    expect(await exists(files('Two'))).toBe(true);

    await sheet.getByRole('button', { name: 'Delete file…' }).click();
    await sheet.getByRole('button', { name: 'Delete file', exact: true }).click();
    await expect(page.locator('#contents .card-name')).toHaveText(['One', 'Three']);
    expect([await exists(files('One')), await exists(files('Two')), await exists(files('Three'))]).toEqual([true, false, true]);
    sheet = await options(page, 'Options for One');
    await expect(sheet.getByRole('heading')).toHaveText('One');
  });

  test('never deletes another book when the question for the first one comes late', async ({ page, title, files }) => {
    const late = Promise.withResolvers<void>();
    const entry = (name: string) => title.entries.find(({ title }) => title === name)!.id;
    await page.route(`**/api/admin/entry-delete/${title.id}/${entry('One')}`, async route => {
      await late.promise;
      await route.continue();
    });
    let sheet = await options(page, 'Options for One');
    await sheet.getByRole('button', { name: 'Delete file…' }).click();
    await sheet.getByRole('button', { name: 'Close' }).first().click();
    sheet = await options(page, 'Options for Two');
    await expect(sheet.getByRole('heading')).toHaveText('Two');
    const answered = page.waitForResponse(`**/api/admin/entry-delete/${title.id}/${entry('One')}`);
    late.resolve();
    await (await answered).finished();

    await expect(sheet.getByRole('button', { name: 'Delete file', exact: true })).toBeHidden();
    await sheet.getByRole('button', { name: 'Delete file…' }).click();
    await sheet.getByRole('button', { name: 'Delete file', exact: true }).click();
    await expect(page.locator('#contents .card-name')).toHaveText(['One', 'Three']);
    expect([await exists(files('One')), await exists(files('Two'))]).toEqual([true, false]);
  });
});
