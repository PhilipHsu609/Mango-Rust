import { appendFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { APIRequestContext } from '@playwright/test';
import { expect, test } from '../fixtures';
import { book, entryByVolume } from '../helpers/catalog';
import { writeVolumes } from '../helpers/library';

const ALPHA = 'Test Manga Alpha';
const BETA = 'Test Manga Beta';

test.use({ serverOptions: { library: directory => writeVolumes(directory, { [ALPHA]: 2, [BETA]: 1 }) } });

interface DeletePreview {
  entry_name: string;
  size_bytes: number;
  mtime_ns: string;
  removes_title: boolean;
}

async function locate(api: APIRequestContext, titleName: string, volume: number) {
  const { title, entry } = await entryByVolume(api, titleName, volume);
  return { tid: title.id, eid: entry.id, url: `/api/admin/entry-delete/${title.id}/${entry.id}` };
}

async function preview(api: APIRequestContext, url: string): Promise<DeletePreview> {
  const response = await api.get(url);
  expect(response.status()).toBe(200);
  expect(response.headers()).not.toHaveProperty('access-control-allow-origin');
  return response.json();
}

const remove = (api: APIRequestContext, url: string, shown: DeletePreview) =>
  api.delete(url, { params: { size: shown.size_bytes, mtime_ns: shown.mtime_ns } });

test.describe('Archive entry delete API', () => {
  test('refuses non-admins on both routes', async ({ admin, reader }) => {
    const { url } = await locate(admin, ALPHA, 1);
    expect((await reader.get(url)).status()).toBe(403);
    expect((await reader.delete(`${url}?size=1&mtime_ns=1`)).status()).toBe(403);
  });

  test('deletes an entry with the previewed values, then reports it gone', async ({ admin }) => {
    const { tid, eid, url } = await locate(admin, ALPHA, 1);
    const shown = await preview(admin, url);
    expect(shown).toMatchObject({ entry_name: `${ALPHA} Vol.01.zip`, mtime_ns: expect.any(String), removes_title: false });
    expect(shown.size_bytes).toBeGreaterThan(0);

    const deleted = await remove(admin, url, shown);
    expect(deleted.status()).toBe(200);
    expect(deleted.headers()).not.toHaveProperty('access-control-allow-origin');
    expect(await deleted.json()).toEqual({ success: true, removes_title: false, redirect: `/book/${tid}`, warnings: [] });

    expect((await book(admin, tid)).entries.map(entry => entry.id)).not.toContain(eid);
    expect(await (await admin.get('/api/admin/entries/missing')).text()).not.toContain(eid);

    const again = await remove(admin, url, shown);
    expect(again.status()).toBe(404);
    expect(await again.json()).toEqual({ success: false, error: 'Entry not found; it may already have been deleted' });
  });

  test('keeps a file that changed after the preview', async ({ admin, server }) => {
    const { url } = await locate(admin, ALPHA, 2);
    const shown = await preview(admin, url);
    await appendFile(join(server.libraryPath, ALPHA, `${ALPHA} Vol.02.zip`), Buffer.from([0]));
    const response = await remove(admin, url, shown);
    expect(response.status()).toBe(409);
    expect(await response.json()).toEqual({ success: false, error: 'This file changed since you opened this dialog' });
  });

  test('rejects confirmation values that are not numbers', async ({ admin }) => {
    const { url } = await locate(admin, ALPHA, 2);
    const response = await admin.delete(`${url}?size=1&mtime_ns=soon`);
    expect(response.status()).toBe(400);
    expect(await response.json()).toEqual({ success: false, error: 'Invalid confirmation values' });
  });

  test('reports that deleting the last entry removes the title', async ({ admin }) => {
    const { url } = await locate(admin, BETA, 1);
    const shown = await preview(admin, url);
    expect(shown.removes_title).toBe(true);
    const response = await remove(admin, url, shown);
    expect(response.status()).toBe(200);
    expect(await response.json()).toMatchObject({ success: true, removes_title: true, redirect: '/library' });
  });
});
