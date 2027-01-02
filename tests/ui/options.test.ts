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

  test('shows the file name to copy from, and changes the name used for sorting', async ({ page, title }) => {
    let sheet = await options(page, 'Options for One');
    await sheet.getByRole('button', { name: 'Name and cover' }).click();
    const fileName = sheet.locator('[data-file-name]');
    await expect(fileName).toHaveText(title.entries.find(entry => entry.title.includes('One'))!.title);
    await fileName.selectText();
    expect(await page.evaluate(() => getSelection()!.toString().trim())).toBe(await fileName.textContent());
    await sheet.getByLabel('Name used for sorting').fill('zzz');
    await sheet.getByRole('button', { name: 'Save changes' }).click();
    await expect(page.locator('#contents .card-name').last()).toHaveText('One');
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

  test('moves a book to a recommended title, after asking', async ({ page, admin, server, title }) => {
    const author = `Author ${randomUUID().slice(0, 8)}`;
    await writeArchive(join(server.libraryPath, author, 'First.zip'), [png(80, 120)]);
    await writeArchive(join(server.libraryPath, title.title, `[Circle (${author})] Lost.zip`), [png(80, 120)]);
    await admin.post('/api/admin/scan');
    await page.reload();

    let sheet = await options(page, 'Options for Lost');
    await sheet.getByRole('button', { name: 'Move to…' }).click();
    await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Move “Lost”');
    await sheet.getByRole('button', { name: `${author} Named after the author` }).click();
    await expect(sheet.getByText(`To ${author}`)).toBeVisible();
    await expect(sheet.getByText('This folder is created.')).toBeHidden();
    await sheet.getByRole('button', { name: 'Back' }).click();
    await sheet.getByRole('button', { name: `${author} Named after the author` }).click();
    await sheet.getByRole('button', { name: 'Move', exact: true }).click();
    await expect(page.locator('#contents .card-name')).toHaveText(['One', 'Three', 'Two']);
    await page.goto(`/book/${(await titleByName(admin, author)).id}`);
    await expect(page.locator('#contents .card-name')).toHaveText(['Lost', 'First']);
  });

  test('moves chosen books to a new folder, and reports one that cannot', async ({ page, server, admin, title }) => {
    const folder = `New ${randomUUID().slice(0, 8)}`;
    await writeArchive(join(server.libraryPath, folder, 'Two.cbz'), [png(80, 120)]);
    await (await options(page, 'Title options')).getByRole('button', { name: 'Select entries' }).click();
    for (const name of ['One', 'Two']) await page.locator('#contents').getByRole('link', { name }).click();
    await page.locator('#select-bar').getByRole('button', { name: 'Move…' }).click();
    const sheet = page.locator('#options-sheet');
    await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Move 2 entries');
    await sheet.getByLabel('Folder').fill(folder);
    await sheet.getByRole('button', { name: 'Next' }).click();
    await expect(sheet.getByText('This folder is created.')).toBeVisible();
    const told = page.waitForEvent('dialog').then(async dialog => {
      await dialog.accept();
      return dialog.message();
    });
    await sheet.getByRole('button', { name: 'Move', exact: true }).click();
    expect(await told).toBe('Two: There is already an entry with this name');
    await expect(page.locator('#contents .card-name')).toHaveText(['Three', 'Two']);
    expect((await titleByName(admin, folder)).entries.map(entry => entry.title).sort()).toEqual(['One', 'Two']);
    expect(title.entries).toHaveLength(3);
  });

  test('joins a title with another, and shows that one', async ({ page, server, admin, title }) => {
    const folder = `Joined ${randomUUID().slice(0, 8)}`;
    await writeArchive(join(server.libraryPath, folder, 'Zero.zip'), [png(80, 120)]);
    await admin.post('/api/admin/scan');
    const sheet = await options(page, 'Title options');
    await sheet.getByRole('button', { name: 'Move all entries to…' }).click();
    await sheet.getByLabel('Folder').fill('..');
    await sheet.getByRole('button', { name: 'Next' }).click();
    await sheet.getByRole('button', { name: 'Move', exact: true }).click();
    await expect(sheet.getByRole('alert')).toHaveText('This is not a valid folder name');
    await sheet.getByRole('button', { name: 'Back' }).click();
    await sheet.getByLabel('Folder').fill(folder);
    await sheet.getByRole('button', { name: 'Next' }).click();
    await expect(sheet.getByText('This folder is created.')).toBeHidden();
    await sheet.getByRole('button', { name: 'Move', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: folder })).toBeVisible();
    await expect(page.getByText('4 entries')).toBeVisible();
    expect(await exists(join(server.libraryPath, title.title))).toBe(false);
  });
});
