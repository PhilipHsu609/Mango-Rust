import { copyFile, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeAll, describe, expect, inject, it, vi } from 'vitest';
import { BASE_URL, login } from './client';
import { type Catalog, catalog, entryByVolume, entryNames, TITLE_NAMES } from '../helpers/catalog';
import { startServer, type TestServer } from '../helpers/server';

const AUTH_HEADER = 'Basic ' + Buffer.from('testuser:testpass123').toString('base64');

async function feed(path: string, baseUrl = BASE_URL, headers: HeadersInit = { Authorization: AUTH_HEADER }) {
  const response = await fetch(`${baseUrl}${path}`, { headers });
  expect(response.status).toBe(200);
  expect(response.headers.get('content-type')).toMatch(/application\/(atom\+)?xml/);
  return response.text();
}

function feedEntries(xml: string) {
  return [...xml.matchAll(/<entry>([\s\S]*?)<\/entry>/g)].map((match) => match[1]);
}

function entryTitle(xml: string) {
  return xml.match(/<title>([^<]*)<\/title>/)?.[1];
}

describe('OPDS catalog API', () => {
  beforeAll(async () => { await login(); });

  it('lists all seven fixture titles with their navigable subsection links', async () => {
    const library = await catalog();
    const entries = feedEntries(await feed('/opds'));
    expect(entries.map(entryTitle).sort()).toEqual(TITLE_NAMES);
    for (const title of library.titles) {
      const entry = entries.find((candidate) => entryTitle(candidate) === title.title)!;
      expect(entry).toContain('rel="subsection"');
      expect(entry).toContain(`/opds/book/${title.id}`);
    }
  });

  it('provides acquisition links that download the requested ZIP volume', async () => {
    const { title, entry } = await entryByVolume('Test Manga Beta', 3);
    const entries = feedEntries(await feed(`/opds/book/${title.id}`));
    expect(entries.map(entryTitle)).toEqual(entryNames('Test Manga Beta'));
    const volume = entries.find((candidate) => entryTitle(candidate) === entry.title)!;
    expect(volume).toContain('rel="http://opds-spec.org/acquisition"');
    const downloadPath = `/api/download/${title.id}/${entry.id}`;
    expect(volume).toContain(downloadPath);
    const download = await fetch(`${BASE_URL}${downloadPath}`, { headers: { Authorization: AUTH_HEADER } });
    expect(download.status).toBe(200);
    const bytes = new Uint8Array(await download.arrayBuffer());
    expect(download.headers.get('content-length')).toBe(String(bytes.length));
    expect(download.headers.get('content-disposition')).toMatch(/^attachment; filename=".+\.zip"$/);
    const rest = await fetch(`${BASE_URL}${downloadPath}`, { headers: { Authorization: AUTH_HEADER, Range: 'bytes=100-' } });
    expect(rest.status).toBe(206);
    expect(new Uint8Array(await rest.arrayBuffer())).toEqual(bytes.subarray(100));
    expect([...bytes.subarray(0, 4)]).toEqual([80, 75, 3, 4]);
  });

  it('leaves unreadable entries out of feeds and title covers', async () => {
    const libraryPath = await mkdtemp(join(tmpdir(), 'mango-unreadable-test-'));
    let server: TestServer | undefined;
    try {
      const page = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>';
      for (const name of ['Broken', 'Mixed']) {
        await mkdir(join(libraryPath, name));
        await writeFile(join(libraryPath, name, 'Vol.01.cbz'), 'not an archive');
      }
      await copyFile(
        join(inject('libraryPath'), 'Test Manga Alpha', 'Test Manga Alpha Vol.01.zip'),
        join(libraryPath, 'Mixed', 'Vol.02.CBZ'),
      );
      // The type of a page comes from its data, not from its name.
      await mkdir(join(libraryPath, 'Mixed', 'Vol.03'));
      await writeFile(join(libraryPath, 'Mixed', 'Vol.03', '1.png'), page);

      server = await startServer({ libraryPath });
      const { url } = server;
      const signedIn = await fetch(`${url}/opds`, { headers: { Authorization: AUTH_HEADER } });
      const session = { Cookie: signedIn.headers.get('set-cookie')!.split(';')[0] };
      const get = (path: string) => fetch(new URL(path, url), { headers: session });
      const library = await vi.waitFor(async () => {
        const scanned: Catalog = await (await get('/api/library')).json();
        expect(scanned.titles).toHaveLength(2);
        return scanned;
      }, 10000);
      const [broken, mixed] = ['Broken', 'Mixed'].map((name) => library.titles.find((title) => title.title === name)!);
      expect(mixed.entries.map((entry) => entry.title)).toEqual(['Vol.01', 'Vol.02', 'Vol.03']);
      const [, readable, svg] = mixed.entries;

      expect(mixed.cover_url).toBe(readable.cover_url);
      expect((await get(broken.cover_url)).headers.get('content-type')).toBe('image/png');

      expect(feedEntries(await feed(`/opds/book/${broken.id}`, url, session))).toEqual([]);
      const entries = feedEntries(await feed(`/opds/book/${mixed.id}`, url, session));
      expect(entries.map(entryTitle)).toEqual(['Vol.02', 'Vol.03']);
      expect(entries[0]).toContain('type="application/vnd.comicbook+zip"');
      const download = await get(`/api/download/${mixed.id}/${readable.id}`);
      expect(download.headers.get('content-type')).toBe('application/vnd.comicbook+zip');

      for (const path of [`/api/page/${mixed.id}/${svg.id}/1`, `/api/cover/${mixed.id}/${svg.id}`]) {
        const image = await get(path);
        expect(image.headers.get('content-type')).toBe('image/svg+xml');
        expect(image.headers.get('content-security-policy')).toMatch(/^sandbox; default-src 'none';/);
      }
    } finally {
      try { await server?.close(); } finally { await rm(libraryPath, { recursive: true, force: true }); }
    }
  }, 30000);
});
