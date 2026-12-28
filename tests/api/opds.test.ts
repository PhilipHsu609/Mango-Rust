import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { APIRequestContext } from '@playwright/test';
import { expect, signIn, test } from '../fixtures';
import { catalog, entryByVolume, entryNames, TITLE_NAMES, titleByName } from '../helpers/catalog';
import { png, writeArchive } from '../helpers/library';
import { READER } from '../helpers/server';

/** The entries of a feed, as XML by title. */
async function feed(api: APIRequestContext, path: string): Promise<[title: string, xml: string][]> {
  const response = await api.get(path);
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toMatch(/application\/(atom\+)?xml/);
  return [...(await response.text()).matchAll(/<entry>([\s\S]*?)<\/entry>/g)]
    .map(([, xml]) => [xml.match(/<title>([^<]*)<\/title>/)![1], xml]);
}

test.describe('OPDS catalog API', () => {
  test('lists all titles with their navigable subsection links', async ({ reader }) => {
    const library = await catalog(reader);
    const entries = new Map(await feed(reader, '/opds'));
    expect([...entries.keys()].sort()).toEqual(TITLE_NAMES);
    for (const { id, title } of library.titles) {
      expect(entries.get(title)).toContain('rel="subsection"');
      expect(entries.get(title)).toContain(`/opds/book/${id}`);
    }
  });

  test('provides acquisition links that download the requested ZIP volume', async ({ reader }) => {
    const { title, entry } = await entryByVolume(reader, 'Test Manga Beta', 3);
    const entries = await feed(reader, `/opds/book/${title.id}`);
    expect(entries.map(([name]) => name)).toEqual(entryNames('Test Manga Beta'));
    const volume = new Map(entries).get(entry.title);
    expect(volume).toContain('rel="http://opds-spec.org/acquisition"');
    const path = `/api/download/${title.id}/${entry.id}`;
    expect(volume).toContain(path);

    const download = await reader.get(path);
    expect(download.status()).toBe(200);
    const bytes = await download.body();
    expect(bytes.subarray(0, 4)).toEqual(Buffer.from('PK\x03\x04'));
    expect(download.headers()['content-length']).toBe(String(bytes.length));
    expect(download.headers()['content-disposition']).toMatch(/^attachment; filename=".+\.zip"$/);
    const rest = await reader.get(path, { headers: { Range: 'bytes=100-' } });
    expect(rest.status()).toBe(206);
    expect(await rest.body()).toEqual(bytes.subarray(100));
  });

  test('leaves unreadable entries out of feeds and title covers', async ({ launch, playwright }) => {
    const server = await launch({
      async library(directory) {
        for (const name of ['Broken', 'Mixed']) {
          await mkdir(join(directory, name));
          await writeFile(join(directory, name, 'Vol.01.cbz'), 'not an archive');
        }
        await writeArchive(join(directory, 'Mixed', 'Vol.02.CBZ'), [png(2, 2)]);
        // The type of a page comes from its data, not from its name.
        await mkdir(join(directory, 'Mixed', 'Vol.03'));
        await writeFile(join(directory, 'Mixed', 'Vol.03', '1.png'), '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>');
      },
    });
    const api = await signIn(playwright, server, READER);
    const broken = await titleByName(api, 'Broken');
    const mixed = await titleByName(api, 'Mixed');
    expect(mixed.entries.map(entry => entry.title)).toEqual(['Vol.01', 'Vol.02', 'Vol.03']);
    const [, readable, svg] = mixed.entries;

    expect(mixed.cover_url).toBe(readable.cover_url);
    expect((await api.get(broken.cover_url)).headers()['content-type']).toBe('image/png');

    expect(await feed(api, `/opds/book/${broken.id}`)).toEqual([]);
    const entries = await feed(api, `/opds/book/${mixed.id}`);
    expect(entries.map(([name]) => name)).toEqual(['Vol.02', 'Vol.03']);
    expect(entries[0][1]).toContain('type="application/vnd.comicbook+zip"');
    const download = await api.get(`/api/download/${mixed.id}/${readable.id}`);
    expect(download.headers()['content-type']).toBe('application/vnd.comicbook+zip');

    for (const path of [`/api/page/${mixed.id}/${svg.id}/1`, `/api/cover/${mixed.id}/${svg.id}`]) {
      const headers = (await api.get(path)).headers();
      expect(headers['content-type']).toBe('image/svg+xml');
      expect(headers['content-security-policy']).toMatch(/^sandbox; default-src 'none';/);
    }
  });
});
