import type { APIRequestContext } from '@playwright/test';
import { expect, test } from '../fixtures';
import { book, type CatalogEntry, type CatalogTitle, entryByVolume, TITLE_NAMES } from '../helpers/catalog';

async function percentages(api: APIRequestContext, titleId: string) {
  return (await book(api, titleId, '?percentage=true')).entry_percentages;
}

async function continueReading(api: APIRequestContext): Promise<{ success: boolean; entries: CatalogEntry[]; entry_percentages: number[] }> {
  const response = await api.get('/api/library/continue_reading');
  expect(response.status()).toBe(200);
  return response.json();
}

async function startReadingNames(api: APIRequestContext) {
  const response = await api.get('/api/library/start_reading');
  expect(response.status()).toBe(200);
  const data: { success: boolean; titles: CatalogTitle[] } = await response.json();
  expect(data.success).toBe(true);
  return data.titles.map(title => title.title).sort();
}

test.describe('Reading progress API', () => {
  test('persists first/final page progress, rejects both boundaries, and selects the next unread volume', async ({ user }) => {
    const { title, entry } = await entryByVolume(user, 'Test Manga Alpha');
    const put = (page: number) => user.put(`/api/progress/${title.id}/${page}?eid=${entry.id}`);
    const nothing = { success: true, entries: [], entry_percentages: [] };
    expect(await percentages(user, title.id)).toEqual([0, 0, 0, 0, 0]);
    expect(await continueReading(user)).toEqual(nothing);
    expect(await startReadingNames(user)).toEqual(TITLE_NAMES);
    const lastRead = async () => (await (await user.get('/api/library/last_read')).json()).last_read;
    expect(await lastRead()).toEqual({});

    for (const page of [1, 10]) {
      const response = await put(page);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: true });
      expect(await percentages(user, title.id)).toEqual([page / 10, 0, 0, 0, 0]);
      const continued = await continueReading(user);
      expect(continued.entries.map(({ id }) => id)).toEqual([page === 1 ? entry.id : title.entries[1].id]);
      expect(continued.entry_percentages).toEqual([page === 1 ? 0.1 : 0]);
      expect(await startReadingNames(user)).toEqual(TITLE_NAMES.slice(1));
      const times = await lastRead();
      expect(Object.keys(times)).toEqual([entry.id]);
      expect(Math.abs(times[entry.id] - Date.now() / 1000)).toBeLessThan(60);
    }
    for (const page of [-1, 11]) {
      const response = await put(page);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: false, error: 'incorrect page value' });
      expect(await percentages(user, title.id)).toEqual([1, 0, 0, 0, 0]);
    }

    await put(0);
    expect(await percentages(user, title.id)).toEqual([0, 0, 0, 0, 0]);
    expect(await startReadingNames(user)).toEqual(TITLE_NAMES);
    expect(await continueReading(user)).toEqual(nothing);
  });

  test('keeps the progress of each user apart', async ({ user, reader }) => {
    const { title, entry } = await entryByVolume(user, 'Test Manga Golf');
    await user.put(`/api/progress/${title.id}/5?eid=${entry.id}`);
    expect(await percentages(user, title.id)).toEqual([0.5, 0, 0, 0, 0]);
    expect(await percentages(reader, title.id)).toEqual([0, 0, 0, 0, 0]);
  });

  test('bulk read/unread changes only selected volumes and rejects invalid actions', async ({ user }) => {
    const { title } = await entryByVolume(user, 'Test Manga Beta');
    const bulk = async (action: string) => {
      const ids = title.entries.slice(0, 2).map(({ id }) => id);
      const response = await user.put(`/api/bulk_progress/${action}/${title.id}`, { data: { ids } });
      expect(response.status()).toBe(200);
      return response.json();
    };
    for (const [action, expected] of [['read', [1, 1, 0, 0, 0]], ['unread', [0, 0, 0, 0, 0]]] as const) {
      expect(await bulk(action)).toEqual({ success: true });
      expect(await percentages(user, title.id)).toEqual(expected);
    }
    expect(await bulk('invalid')).toEqual({ success: false, error: 'Unknow action invalid' });
    expect(await percentages(user, title.id)).toEqual([0, 0, 0, 0, 0]);
  });

  test('preserves Mango missing-target and numeric parse error envelopes', async ({ reader }) => {
    const missing = await reader.put('/api/progress/nonexistent-title/1');
    expect(missing.status()).toBe(200);
    expect(await missing.json()).toEqual({ success: false, error: 'Nil assertion failed' });
    const { title, entry } = await entryByVolume(reader, 'Test Manga Charlie');
    const invalid = await reader.put(`/api/progress/${title.id}/not-a-page?eid=${entry.id}`);
    expect(invalid.status()).toBe(200);
    expect(await invalid.json()).toEqual({ success: false, error: 'Invalid Int32: not-a-page' });
    expect(await percentages(reader, title.id)).toEqual([0, 0, 0, 0, 0]);
  });

  test('rejects malformed bulk JSON without changing the progress', async ({ reader }) => {
    const { title } = await entryByVolume(reader, 'Test Manga Delta');
    const response = await reader.put(`/api/bulk_progress/read/${title.id}`, {
      headers: { 'Content-Type': 'application/json' }, data: Buffer.from('{'),
    });
    expect(response.status()).toBe(200);
    expect(await response.json()).toMatchObject({ success: false, error: expect.any(String) });
    expect(await percentages(reader, title.id)).toEqual([0, 0, 0, 0, 0]);
  });

  test('groups all newly scanned volumes into seven recent title cards', async ({ reader }) => {
    const response = await reader.get('/api/library/recently_added');
    expect(response.status()).toBe(200);
    const data: { success: boolean; items: { item: CatalogTitle; percentage: number; count: number }[] } = await response.json();
    expect(data.success).toBe(true);
    expect(data.items.map(({ item }) => item.title).sort()).toEqual(TITLE_NAMES);
    expect(data.items.map(({ count }) => count)).toEqual([5, 5, 5, 5, 5, 5, 5]);
    expect(data.items.map(({ percentage }) => percentage)).toEqual([-1, -1, -1, -1, -1, -1, -1]);
  });
});
