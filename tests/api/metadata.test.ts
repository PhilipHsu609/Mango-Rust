import { expect, signIn, test } from '../fixtures';
import { book, catalog, entryByVolume, TITLE_NAMES, titleByName } from '../helpers/catalog';
import { writeVolumes } from '../helpers/library';
import { ADMIN } from '../helpers/server';

test.describe('Title metadata API', () => {
  for (const path of [
    '/api/admin/display_name/nonexistent-title/name',
    '/api/admin/sort_title/nonexistent-title?name=ignored',
  ]) {
    test(`returns the Mango JSON error for ${path}`, async ({ admin }) => {
      const response = await admin.put(path);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: false, error: 'Nil assertion failed' });
    });
  }

  test('persists decoded display names for API and HTML readers', async ({ admin }) => {
    const title = await titleByName(admin, 'Test Manga Echo');
    const rename = (name: string) => admin.put(`/api/admin/display_name/${title.id}/${encodeURIComponent(name)}`);
    try {
      const response = await rename('Contract Display & Volume');
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: true });
      expect((await book(admin, title.id, '?depth=0')).display_name).toBe('Contract Display & Volume');
      const page = await admin.get(`/book/${title.id}`);
      expect(page.status()).toBe(200);
      expect(await page.text()).toContain('Contract Display &amp; Volume');
    } finally {
      await rename(title.display_name);
    }
  });

  test('persists sort-title overrides and changes the complete library order', async ({ admin }) => {
    const { id } = await titleByName(admin, 'Test Manga Golf');
    try {
      const response = await admin.put(`/api/admin/sort_title/${id}?name=Aardvark`);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: true });
      expect((await book(admin, id, '?depth=0')).sort_title).toBe('Aardvark');
      expect((await catalog(admin, '?depth=0')).titles.map(title => title.title)).toEqual([
        'Test Manga Golf', ...TITLE_NAMES.slice(0, -1),
      ]);
    } finally {
      await admin.put(`/api/admin/sort_title/${id}`);
    }
  });

  test('does not apply an entry sort-title override through the wrong title', async ({ admin }) => {
    const other = await titleByName(admin, 'Test Manga Alpha');
    const { title: owner, entry } = await entryByVolume(admin, 'Test Manga Beta');
    try {
      const response = await admin.put(`/api/admin/sort_title/${other.id}?eid=${entry.id}&name=Must%20Not%20Be%20Applied`);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: true });
      expect((await book(admin, owner.id)).entries.find(({ id }) => id === entry.id)?.sort_title).toBe(entry.sort_title);
    } finally {
      await admin.put(`/api/admin/sort_title/${owner.id}?eid=${entry.id}`);
    }
  });

  test('persists and serves title and entry cover uploads and exposes the entry cover in OPDS', async ({ launch, playwright }) => {
    const server = await launch({ library: directory => writeVolumes(directory, { 'Test Manga Alpha': 1 }) });
    const admin = await signIn(playwright, server, ADMIN);
    const visitor = await playwright.request.newContext({ baseURL: server.url, maxRedirects: 0 });
    const { title, entry } = await entryByVolume(admin, 'Test Manga Alpha');
    const upload = async (content: Buffer, mimeType: string, params = {}) => {
      const response = await admin.post('/api/admin/upload/cover', {
        params: { tid: title.id, ...params },
        multipart: { file: { name: mimeType === 'image/png' ? 'cover.png' : 'cover.svg', mimeType, buffer: content } },
      });
      expect(response.status()).toBe(200);
      return response.json();
    };

    expect(await upload(Buffer.from('<html><script>alert(1)</script></html>'), 'image/png'))
      .toMatchObject({ success: false, error: expect.stringContaining('not an image') });
    expect(await upload(Buffer.alloc(33 * 1024 * 1024), 'image/png'))
      .toMatchObject({ success: false, error: expect.stringContaining('up to 32 MB') });

    for (const kind of ['title', 'entry']) {
      const image = `<svg xmlns="http://www.w3.org/2000/svg"><title>${kind} cover</title></svg>`;
      expect(await upload(Buffer.from(image), 'image/svg+xml', kind === 'entry' ? { eid: entry.id } : {})).toEqual({ success: true });
      const detail = await book(admin, title.id);
      const coverUrl = kind === 'title' ? detail.cover_url : detail.entries[0].cover_url;
      const refused = await visitor.get(coverUrl);
      expect(refused.status()).toBe(303);
      expect(refused.headers()['location']).toBe('/login');
      const served = await admin.get(coverUrl);
      expect(served.status()).toBe(200);
      expect(served.headers()['content-security-policy']).toMatch(/^sandbox; default-src 'none';/);
      expect(await served.text()).toBe(image);
      if (kind === 'entry') expect(await (await admin.get(`/opds/book/${title.id}`)).text()).toContain(coverUrl);
    }
  });
});
