import { rm } from 'node:fs/promises';
import { join } from 'node:path';
import { expect, signIn, test } from '../fixtures';
import { book, catalog, entryByVolume, titleByName, TITLE_NAMES } from '../helpers/catalog';
import { writeVolumes } from '../helpers/library';
import { ADMIN } from '../helpers/server';

test.describe('Library maintenance API', () => {
  test('rescans the complete library and reports elapsed milliseconds', async ({ admin }) => {
    const response = await admin.post('/api/admin/scan');
    expect(response.status()).toBe(200);
    const result = await response.json();
    expect(result.titles).toBe(7);
    expect(result.milliseconds).toBeGreaterThanOrEqual(0);
    expect((await catalog(admin)).titles.map(title => title.title)).toEqual(TITLE_NAMES);
  });

  test('keeps IDs, progress, tags, names and logins over a restart', async ({ launch, playwright }) => {
    const server = await launch({ library: directory => writeVolumes(directory, { Kept: 2 }) });
    const admin = await signIn(playwright, server, ADMIN);
    const { title, entry } = await entryByVolume(admin, 'Kept');
    await admin.put(`/api/progress/${title.id}/4?eid=${entry.id}`);
    await admin.put(`/api/admin/tags/${title.id}/favorite`);
    await admin.put(`/api/admin/display_name/${title.id}/Shown%20Name`);

    await server.restart();

    const after = await book(admin, title.id, '?percentage=true');
    expect(after).toMatchObject({ id: title.id, display_name: 'Shown Name', entry_percentages: [0.4, 0] });
    expect(after.entries.map(({ id }) => id)).toEqual(title.entries.map(({ id }) => id));
    expect(await (await admin.get(`/api/tags/${title.id}`)).json()).toMatchObject({ tags: ['favorite'] });
  });

  test('lists removed files as missing and restores their ID when they come back', async ({ launch, playwright }) => {
    const server = await launch({ library: directory => writeVolumes(directory, { Gone: 1, Stays: 1 }) });
    const admin = await signIn(playwright, server, ADMIN);
    const { id } = await titleByName(admin, 'Gone');
    const scan = async () => (await (await admin.post('/api/admin/scan')).json()).titles;
    const missing = async () => (await (await admin.get('/api/admin/titles/missing')).text());

    await rm(join(server.libraryPath, 'Gone'), { recursive: true });
    expect(await scan()).toBe(1);
    expect(await missing()).toContain(id);

    await writeVolumes(server.libraryPath, { Gone: 1 });
    expect(await scan()).toBe(2);
    expect((await titleByName(admin, 'Gone')).id).toBe(id);
    expect(await missing()).not.toContain(id);
  });
});
