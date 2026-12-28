import { expect, test } from '../fixtures';
import { book, catalog, entryNames, TITLE_NAMES, titleByName } from '../helpers/catalog';

test.describe('Catalog sorting API', () => {
  // The order belongs to the user, so a new user leaves the other tests alone.
  test('persists independent title and library orders', async ({ user }) => {
    const { id } = await titleByName(user, 'Test Manga Delta');
    const update = await user.put('/api/sort_opt', { data: { tid: id, sort: 'title', ascend: false } });
    expect(update.status()).toBe(200);
    expect(await update.json()).toEqual({ success: true });
    expect(await (await user.get(`/api/sort_opt?tid=${id}`)).json()).toEqual({ method: 'title', ascend: false });
    const reversed = entryNames('Test Manga Delta').reverse();
    expect((await book(user, id)).entries.map(entry => entry.title)).toEqual(reversed);

    for (const ascend of [false, true]) {
      const updateLibrary = await user.put('/api/sort_opt', { data: { sort: 'title', ascend } });
      expect(updateLibrary.status()).toBe(200);
      expect(await updateLibrary.json()).toEqual({ success: true });
      const library = await catalog(user);
      expect(library.titles.map(title => title.title)).toEqual(ascend ? TITLE_NAMES : TITLE_NAMES.toReversed());
      const embedded = library.titles.find(title => title.id === id)!;
      expect(embedded.entries.map(entry => entry.title)).toEqual(ascend ? entryNames('Test Manga Delta') : reversed);
      expect((await book(user, id)).entries.map(entry => entry.title)).toEqual(reversed);
    }
  });

  test('returns Mango JSON errors for missing sort targets', async ({ reader }) => {
    const read = await reader.get('/api/sort_opt?tid=nonexistent-title');
    const update = await reader.put('/api/sort_opt', { data: { tid: 'nonexistent-title', sort: 'name', ascend: true } });
    for (const response of [read, update]) {
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: false, error: 'Nil assertion failed' });
    }
  });

  test('rejects malformed sort JSON without changing the selected order', async ({ reader }) => {
    const before = await (await reader.get('/api/sort_opt')).json();
    const response = await reader.put('/api/sort_opt', { headers: { 'Content-Type': 'application/json' }, data: Buffer.from('{') });
    expect(response.status()).toBe(200);
    expect(await response.json()).toMatchObject({ success: false, error: expect.any(String) });
    expect(await (await reader.get('/api/sort_opt')).json()).toEqual(before);
  });
});
