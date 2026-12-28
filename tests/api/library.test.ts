import { expect, test } from '../fixtures';
import { book, catalog, entryByVolume, entryNames, TITLE_NAMES, titleByName } from '../helpers/catalog';

test.describe('Catalog API', () => {
  test('lists all titles with their five ten-page volumes', async ({ reader }) => {
    const library = await catalog(reader);
    expect(library.titles.map(title => title.title)).toEqual(TITLE_NAMES);
    for (const title of library.titles) {
      expect(title.id).toEqual(expect.any(String));
      expect(title.entries.map(entry => entry.title)).toEqual(entryNames(title.title));
      expect(title.entries.map(entry => entry.pages)).toEqual([10, 10, 10, 10, 10]);
      expect(title.titles).toEqual([]);
    }
  });

  test('returns the requested title and its complete entries', async ({ reader }) => {
    const title = await titleByName(reader, 'Test Manga Beta');
    const detail = await book(reader, title.id);
    expect(detail).toMatchObject({ id: title.id, title: 'Test Manga Beta', titles: [] });
    expect(detail.entries.map(({ title, pages }) => ({ title, pages }))).toEqual(
      entryNames('Test Manga Beta').map(title => ({ title, pages: 10 })),
    );
  });

  test('uses full-depth defaults for nonnumeric depth parameters', async ({ reader }) => {
    expect(await catalog(reader, '?depth=not-a-number')).toEqual(await catalog(reader));
    const title = await titleByName(reader, 'Test Manga Alpha');
    expect(await book(reader, title.id, '?depth=not-a-number')).toEqual(await book(reader, title.id));
  });

  test('returns a plain-text 404 for a missing title', async ({ reader }) => {
    const response = await reader.get('/api/book/nonexistent-id');
    expect(response.status()).toBe(404);
    expect(response.headers()['content-type']).toContain('text/plain');
  });

  test('returns the Mango download error for a missing entry', async ({ reader }) => {
    const response = await reader.get('/api/download/nonexistent-title/nonexistent-entry');
    expect(response.status()).toBe(404);
    expect(response.headers()['content-type']).toContain('text/plain');
    expect(await response.text()).toBe('Nil assertion failed');
  });

  test('serves the first and final PNG pages but rejects pages outside the archive', async ({ reader }) => {
    const { title, entry } = await entryByVolume(reader, 'Test Manga Charlie');
    const page = (number: number | string) => reader.get(`/api/page/${title.id}/${entry.id}/${number}`);
    for (const number of [1, 10]) {
      const response = await page(number);
      expect(response.status()).toBe(200);
      expect(response.headers()['content-type']).toBe('image/png');
      expect([...(await response.body()).subarray(0, 8)]).toEqual([137, 80, 78, 71, 13, 10, 26, 10]);
    }
    const preview = await page('1?preview');
    expect(preview.status()).toBe(200);
    expect(preview.headers()['content-type']).toBe('image/jpeg');
    for (const number of [0, 11]) expect((await page(number)).status()).toBe(500);
  });

  test('preserves the Mango numeric-path parse error', async ({ reader }) => {
    const response = await reader.get('/api/page/nonexistent-title/nonexistent-entry/not-a-page');
    expect(response.status()).toBe(500);
    expect(await response.text()).toBe('Invalid Int32: not-a-page');
  });
});
