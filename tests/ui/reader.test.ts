import { expect, test as base } from './fixtures';
import { titleByName } from '../helpers/catalog';
import { Reader } from '../helpers/reader';

const test = base.extend<{ reading: Reader }>({
  reading: ({ page, user }, use) => use(new Reader(page, user)),
});

test.describe('Reader in scroll mode', () => {
  test('opens on the page of the address and stays there', async ({ page, reading }) => {
    await reading.open('Long', 12);
    await expect(reading.image(12)).toBeInViewport({ ratio: 0.5 });
    await expect(reading.position).toHaveText('12 / 30');
    await expect(page).toHaveURL(/\/12$/);
  });

  test('saves the page on leaving and continues there', async ({ page, reading, user }) => {
    const { id } = await titleByName(user, 'Tall Tales');
    await page.goto(`/book/${id}`);
    const card = page.locator('#contents li').filter({ hasText: 'Long' });
    await card.getByRole('link').click();
    await reading.ready();
    await reading.scrollTo(8);
    await reading.exit();

    // The title page is shown again, and not in its old state.
    await expect(page).toHaveURL(`/book/${id}`);
    await expect(card).toContainText('Page 8 of 30');
    await card.getByRole('link').click();
    await reading.ready();
    await expect(reading.position).toHaveText('8 / 30');
    await expect(reading.image(8)).toBeInViewport({ ratio: 0.5 });
  });

  test('finishes a book at the end and offers others', async ({ page, reading }) => {
    await reading.open('Long', 28);
    await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
    await expect.poll(() => reading.savedPage('Long')).toBe(30);
    await page.getByRole('link', { name: 'Short' }).last().click();
    await reading.ready();
    await expect(reading.position).toHaveText('1 / 3');
  });

  // Safari once gave pages that were not loaded yet no height, so a jump ended up elsewhere.
  test('jumps to a page far ahead', async ({ reading }) => {
    await reading.open('Long');
    await reading.seek(22);
    await expect(reading.image(22)).toBeInViewport({ ratio: 0.5 });
    await expect(reading.position).toHaveText('22 / 30');
    await reading.exit();
    expect(await reading.savedPage('Long')).toBe(22);
  });

  test('keeps a book finished when flipping back from the end', async ({ reading }) => {
    await reading.open('Long', 28);
    await reading.seek(30);
    await expect.poll(() => reading.savedPage('Long')).toBe(30);
    await reading.seek(29);
    await reading.exit();
    expect(await reading.savedPage('Long')).toBe(30);
  });

  test('keeps a finished book finished after a look at its start', async ({ reading, user }) => {
    const { id, entries } = await titleByName(user, 'Tall Tales');
    await user.put(`/api/progress/${id}/30?eid=${entries[0].id}`);
    await reading.open('Long');
    await expect(reading.position).toHaveText('1 / 30');
    await reading.seek(4);
    await reading.exit();
    expect(await reading.savedPage('Long')).toBe(30);
  });

  test('saves the progress of a finished book that is read again', async ({ reading, user }) => {
    const { id, entries } = await titleByName(user, 'Tall Tales');
    await user.put(`/api/progress/${id}/30?eid=${entries[0].id}`);
    await reading.open('Long');
    await reading.seek(12);
    await reading.exit();
    expect(await reading.savedPage('Long')).toBe(12);
    await reading.open('Long');
    await expect(reading.position).toHaveText('12 / 30');
  });

  test('saves the page when leaving with the Back button of the browser', async ({ page, reading }) => {
    await page.goto('/library');
    await reading.open('Long');
    await reading.seek(3);
    await page.goBack();
    await expect(page).toHaveURL('/library');
    await expect.poll(() => reading.savedPage('Long')).toBe(3);
  });

  test('warns while the progress cannot be saved', async ({ page, reading }) => {
    await reading.open('Long');
    const warning = page.getByRole('alert').filter({ hasText: 'not being saved' });
    await page.route('**/api/progress/**', route => route.abort());
    await reading.seek(10);
    await expect(warning).toBeVisible();
    await page.unroute('**/api/progress/**');
    await reading.seek(20);
    await expect.poll(() => reading.savedPage('Long')).toBe(20);
    await expect(warning).toBeHidden();
  });

  test('recovers when the page sizes could not be loaded', async ({ page, reading, user }) => {
    const { id, entries } = await titleByName(user, 'Tall Tales');
    await page.route('**/api/dimensions/**', route => route.abort(), { times: 1 });
    await page.goto(`/reader/${id}/${entries[0].id}/2`);
    await page.getByRole('button', { name: 'Try again' }).click();
    await reading.ready();
    await expect(reading.image(2)).toBeInViewport();
  });

  test('loads each page once and only a few ahead', async ({ page, reading }) => {
    const requested: number[] = [];
    page.on('request', request => {
      const number = request.url().match(/\/api\/page\/[^/]+\/[^/]+\/(\d+)$/)?.[1];
      if (number) requested.push(Number(number));
    });
    await reading.open('Long', 10);
    const loaded = (number: number) => reading.image(number).evaluate((image: HTMLImageElement) => image.complete && image.naturalWidth > 0);
    for (const number of [9, 15]) await expect.poll(() => loaded(number)).toBe(true);
    expect(requested[0]).toBe(10);
    expect(requested.toSorted((a, b) => a - b)).toEqual([9, 10, 11, 12, 13, 14, 15]);
  });

  test('returns to the title page from a tab of its own', async ({ context, page, reading, user }) => {
    const title = await titleByName(user, 'Tall Tales');
    await page.goto(`/book/${title.id}`);
    const opened = context.waitForEvent('page');
    await page.evaluate(url => { window.open(url); }, `/reader/${title.id}/${title.entries[0].id}`);
    const tab = new Reader(await opened, user);
    await tab.ready();
    await tab.exit();
    await expect(tab.page).toHaveURL(`/book/${title.id}`);
    await expect(reading.page).toHaveURL(`/book/${title.id}`);
  });
});
