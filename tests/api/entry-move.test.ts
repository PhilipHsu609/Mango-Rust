import { execFile } from 'node:child_process';
import { access, mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { promisify } from 'node:util';
import type { APIRequestContext } from '@playwright/test';
import { expect, test as base } from '../fixtures';
import { book, catalog, entryByName, titleByName } from '../helpers/catalog';
import { png, writeArchive } from '../helpers/library';
import type { TestServer } from '../helpers/server';

/** Files by folder. The names are the ones of a downloader: `(event) [circle (author)] Work`. */
const LIBRARY: Record<string, string[]> = {
  Aoi: ['[Blue Club (Aoi)] One.zip', '[Blue Club (Aoi)] Two.cbz'],
  'Ken-1': ['[Ken Works (Ken-1)] Good.zip'],
  'ken-1': ['[Ken Works (Ken-1)] Small Letters.zip'],
  'Red Club': ['[Red Club] Alone.zip'],
  Wrong: ['(C99) [Blue Club (Ａｏｉ)] Lost [DL].zip', '[Red Club] Also Lost.zip', '[Nobody (Mika、Ken-1)] Both.zip', '[Mystery (New Person)] Unknown.zip'],
  Other: ['[Somebody (Mika)] First.zip', '[Somebody (Mika)] Second.zip'],
};

const test = base.extend<{ api: APIRequestContext }>({ api: ({ admin }, use) => use(admin) });
test.use({
  serverOptions: {
    library: async directory => {
      for (const [folder, files] of Object.entries(LIBRARY)) {
        for (const [index, file] of files.entries()) await writeArchive(join(directory, folder, file), Array(3 + index).fill(png(20, 30)));
      }
    },
  },
});

const exists = (file: string) => access(file).then(() => true, () => false);
const move = (api: APIRequestContext, title: string, data: object) => api.post(`/api/admin/move/${title}`, { data });
const add = async (api: APIRequestContext, server: TestServer, folder: string, ...files: string[]) => {
  for (const file of files) await writeArchive(join(server.libraryPath, folder, file), Array(10).fill(png(20, 30)));
  await api.post('/api/admin/scan');
};
const info = async (server: TestServer, folder: string) => JSON.parse(await readFile(join(server.libraryPath, folder, 'info.json'), 'utf8'));
const missing = async (api: APIRequestContext) => {
  const lists = await Promise.all(['titles', 'entries'].map(async kind => (await api.get(`/api/admin/${kind}/missing`)).json()));
  return [...(lists[0].titles ?? []), ...(lists[1].entries ?? [])].map((item: { path: string }) => item.path);
};

test.describe('Recommended destinations', () => {
  const recommend = async (api: APIRequestContext, folder: string, ...files: string[]) => {
    const title = await titleByName(api, folder);
    const ids = files.map(file => title.entries.find(entry => entry.title.includes(file))!.id);
    const response = await api.get(`/api/admin/move/${title.id}`, { params: ids.length ? { entries: ids.join() } : {} });
    expect(response.status()).toBe(200);
    const { destinations, new_folder } = await response.json();
    return { new_folder, destinations: destinations.map(({ name, reason }: { name: string; reason: string }) => `${name}: ${reason}`) };
  };

  test('come from the author, then the circle, then other entries of the author', async ({ api }) => {
    expect(await recommend(api, 'Wrong', ' Lost [DL]')).toEqual({ destinations: ['Aoi: Named after the author'], new_folder: null });
    expect(await recommend(api, 'Wrong', 'Also Lost')).toEqual({ destinations: ['Red Club: Named after the club'], new_folder: null });
    expect(await recommend(api, 'Wrong', 'Both')).toEqual({
      destinations: ['Ken-1: Named after the author', 'ken-1: Named after the author', 'Other: Has 2 entries by Mika'],
      new_folder: null,
    });
  });

  test('offer a new folder when none has the name', async ({ api }) => {
    expect(await recommend(api, 'Wrong', 'Unknown')).toEqual({ destinations: [], new_folder: 'New Person' });
  });

  test('of a whole title start with almost the same name', async ({ api }) => {
    expect(await recommend(api, 'ken-1')).toEqual({ destinations: ['Ken-1: Almost the same name', 'Wrong: Has an entry by Ken-1'], new_folder: null });
  });

  test('are for administrators, and need a known title and entry', async ({ api, reader }) => {
    const { id } = await titleByName(api, 'Aoi');
    expect((await reader.get(`/api/admin/move/${id}`)).status()).toBe(403);
    expect((await move(reader, id, { new_folder: 'Nope' })).status()).toBe(403);
    expect((await api.get('/api/admin/move/none')).status()).toBe(404);
    expect((await api.get(`/api/admin/move/${id}?entries=none`)).status()).toBe(404);
  });
});

test.describe('Moving entries', () => {
  test('keeps the ID, pages, progress, dates and cover of a book', async ({ api, server, reader }) => {
    await add(api, server, 'Kept A', 'Stays.zip', 'Goes.zip');
    await add(api, server, 'Kept B', 'There.zip');
    const { title, entry } = await entryByName(api, 'Kept A', 'Goes');
    const target = await titleByName(api, 'Kept B');
    for (const [user, page] of [[api, 4], [reader, 10]] as const) await user.put(`/api/progress/${title.id}/${page}?eid=${entry.id}`);
    await api.get(`/api/dimensions/${title.id}/${entry.id}`);
    const cover = { name: 'c.png', mimeType: 'image/png', buffer: png(5, 5) };
    expect(await (await api.post('/api/admin/upload/cover', { params: { tid: title.id, eid: entry.id }, multipart: { file: cover } })).json()).toMatchObject({ success: true });
    await api.put(`/api/admin/sort_title/${title.id}?eid=${entry.id}&name=zzz`);
    const before = await info(server, 'Kept A');
    const cover_url = (await book(api, title.id)).entries.find(({ id }) => id === entry.id)!.cover_url;

    const response = await move(api, title.id, { entries: [entry.id], title: target.id });
    expect(response.status()).toBe(200);
    expect(response.headers()).not.toHaveProperty('access-control-allow-origin');
    expect(await response.json()).toEqual({ success: true, moved: 1, kept: [], title_id: target.id, removes_title: false, warnings: [] });

    expect((await readdir(join(server.libraryPath, 'Kept A'))).sort()).toEqual(['Stays.zip', 'info.json']);
    expect((await readdir(join(server.libraryPath, 'Kept B'))).sort()).toEqual(['Goes.zip', 'There.zip', 'info.json']);
    expect((await book(api, title.id)).entries.map(({ title }) => title)).toEqual(['Stays']);
    const moved = (await book(api, target.id)).entries.find(({ id }) => id === entry.id);
    expect(moved).toMatchObject({ title: 'Goes', pages: 10, sort_title: 'zzz', cover_url });
    const [left, now] = [await info(server, 'Kept A'), await info(server, 'Kept B')];
    for (const user of ['testuser', 'testuser2']) {
      expect(now.progress[user].Goes).toBe(before.progress[user].Goes);
      expect(now.last_read[user].Goes).toBe(before.last_read[user].Goes);
    }
    expect(now.date_added.Goes).toBe(before.date_added.Goes);
    expect(JSON.stringify(left)).not.toContain('Goes');
    expect(await missing(api)).toEqual([]);

    // A reader opened before still loads pages and saves progress.
    for (const path of [`page/${title.id}/${entry.id}/2`, `cover/${title.id}/${entry.id}`]) expect((await api.get(`/api/${path}`)).status()).toBe(200);
    expect((await (await api.get(`/api/dimensions/${title.id}/${entry.id}`)).json()).dimensions).toHaveLength(10);
    expect(await (await api.put(`/api/progress/${title.id}/6?eid=${entry.id}`)).json()).toEqual({ success: true });
    expect((await info(server, 'Kept B')).progress.testuser.Goes).toBe(6);

    // And after the library is read anew.
    await server.restart();
    expect((await book(api, target.id)).entries.map(({ id }) => id)).toContain(entry.id);
  });

  test('joins a title with another, and removes its folder', async ({ api, server }) => {
    await add(api, server, 'Join A', '1.zip', '2.zip');
    await add(api, server, 'Join B', '3.zip');
    const [from, to] = [await titleByName(api, 'Join A'), await titleByName(api, 'Join B')];
    for (const [id, tag] of [[from.id, 'both'], [from.id, 'moved'], [to.id, 'both']]) await api.put(`/api/admin/tags/${id}/${tag}`);

    expect(await (await move(api, from.id, { title: to.id })).json()).toMatchObject({ moved: 2, kept: [], removes_title: true, title_id: to.id });

    const joined = await book(api, to.id);
    expect(joined.entries.map(({ id }) => id)).toEqual(expect.arrayContaining([...from.entries, ...to.entries].map(({ id }) => id)));
    expect((await (await api.get(`/api/tags/${to.id}`)).json()).tags.sort()).toEqual(['both', 'moved']);
    expect(await exists(join(server.libraryPath, 'Join A'))).toBe(false);
    expect((await api.get(`/api/book/${from.id}`)).status()).toBe(404);
    expect(await missing(api)).toEqual([]);
  });

  test('keeps the old folder if it holds anything else', async ({ api, server }) => {
    await add(api, server, 'Notes', 'Book.zip');
    await writeFile(join(server.libraryPath, 'Notes', 'notes.txt'), 'keep me');
    const title = await titleByName(api, 'Notes');
    expect(await (await move(api, title.id, { new_folder: 'Notes 2' })).json()).toMatchObject({ moved: 1, removes_title: true });
    expect((await readdir(join(server.libraryPath, 'Notes'))).sort()).toEqual(['info.json', 'notes.txt']);
    expect(await missing(api)).toEqual([]);
  });

  test('never replaces a book with the same name', async ({ api, server }) => {
    await add(api, server, 'Same A', 'Vol 1.zip', 'Vol 2.zip');
    // Another extension, but the same name in the library.
    await add(api, server, 'Same B', 'Vol 1.cbz');
    const [from, to] = [await titleByName(api, 'Same A'), await titleByName(api, 'Same B')];
    await api.put(`/api/progress/${to.id}/7?eid=${to.entries[0].id}`);
    const before = await readFile(join(server.libraryPath, 'Same B', 'Vol 1.cbz'));

    expect(await (await move(api, from.id, { title: to.id })).json()).toMatchObject({
      moved: 1, removes_title: false, kept: [{ name: 'Vol 1', reason: 'There is already an entry with this name' }],
    });
    expect(await readFile(join(server.libraryPath, 'Same B', 'Vol 1.cbz'))).toEqual(before);
    expect((await readdir(join(server.libraryPath, 'Same B'))).sort()).toEqual(['Vol 1.cbz', 'Vol 2.zip', 'info.json']);
    expect((await info(server, 'Same B')).progress.testuser['Vol 1']).toBe(7);
    expect(await exists(join(server.libraryPath, 'Same A', 'Vol 1.zip'))).toBe(true);

    // Nothing left to move: nothing changes, also no new folder.
    await mkdir(join(server.libraryPath, 'Same C'));
    await writeFile(join(server.libraryPath, 'Same C', 'Vol 1.txt'), '');
    expect(await (await move(api, from.id, { new_folder: 'Same C' })).json()).toMatchObject({ moved: 0, removes_title: false });
    expect(await exists(join(server.libraryPath, 'Same A', 'Vol 1.zip'))).toBe(true);
  });

  test('moves a broken book, but no folder of pictures', async ({ api, server }) => {
    await mkdir(join(server.libraryPath, 'Mixed', 'Loose'), { recursive: true });
    await writeFile(join(server.libraryPath, 'Mixed', 'Loose', '1.png'), png(5, 5));
    await writeFile(join(server.libraryPath, 'Mixed', 'Bad.zip'), 'not an archive');
    await api.post('/api/admin/scan');
    const title = await titleByName(api, 'Mixed');
    expect(await (await move(api, title.id, { new_folder: '新しい Folder' })).json()).toMatchObject({
      moved: 1, kept: [{ name: 'Loose', reason: 'Only archive files can be moved' }], removes_title: false,
    });
    expect(await exists(join(server.libraryPath, '新しい Folder', 'Bad.zip'))).toBe(true);
    expect(await exists(join(server.libraryPath, 'Mixed', 'Loose', '1.png'))).toBe(true);
  });

  test('refuses destinations it cannot use', async ({ api, server }) => {
    const title = await titleByName(api, 'Red Club');
    const before = (await readdir(server.libraryPath)).sort();
    for (const name of ['', '  ', '.', '..', '.hidden', '../outside', 'a/b', 'a\\b', 'Red Club']) {
      const response = await move(api, title.id, { new_folder: name });
      expect(response.status(), name).toBe(422);
      expect((await response.json()).success).toBe(false);
    }
    expect((await move(api, title.id, { title: title.id })).status()).toBe(422);
    expect((await move(api, title.id, { title: 'none' })).status()).toBe(404);
    expect((await move(api, title.id, { entries: ['none'], new_folder: 'X' })).status()).toBe(404);
    expect((await move(api, title.id, { entries: [], new_folder: 'X' })).status()).toBe(404);
    expect((await move(api, title.id, {})).status()).toBe(400);
    expect((await move(api, title.id, { title: 'a', new_folder: 'b' })).status()).toBe(400);
    expect((await readdir(server.libraryPath)).sort()).toEqual(before);
  });

  test('leaves everything as it was when the files cannot be moved', async ({ api, server }) => {
    test.skip(process.getuid?.() === 0, 'root may write everywhere');
    await add(api, server, 'Locked', 'Book.zip');
    const title = await titleByName(api, 'Locked');
    const folder = join(server.libraryPath, 'Locked');
    await promisify(execFile)('chmod', ['555', folder]);
    try {
      const result = await (await move(api, title.id, { new_folder: 'Unlocked' })).json();
      expect(result).toMatchObject({ moved: 0, removes_title: false, kept: [{ name: 'Book' }] });
      expect(await exists(join(server.libraryPath, 'Unlocked'))).toBe(false);
      expect((await catalog(api)).titles.find(({ id }) => id === title.id)?.entries).toHaveLength(1);
    } finally {
      await promisify(execFile)('chmod', ['755', folder]);
    }
  });
});
