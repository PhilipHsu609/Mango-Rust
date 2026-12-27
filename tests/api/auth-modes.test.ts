import { afterEach, describe, expect, inject, it } from 'vitest';
import type { Catalog } from '../helpers/catalog';
import { startServer, type TestServer } from '../helpers/server';
import { REGULAR_USER, TEST_USER } from '../helpers/test-users';

let server: TestServer | undefined;

async function startWithConfig(
  settings: Record<string, string | number | boolean>,
  configArgs?: (configPath: string) => string[],
): Promise<TestServer> {
  server = await startServer({ settings, configArgs, env: { PORT: '1' } });
  return server;
}

afterEach(async () => {
  await server?.close();
  server = undefined;
});

describe('configured authentication modes', () => {
  it('uses the configured default user and its administrator role when login is disabled', async () => {
    const { url } = await startWithConfig({ disable_login: true, default_username: TEST_USER.username });
    const response = await fetch(`${url}/api/admin/users`);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual(expect.arrayContaining([
      { username: TEST_USER.username, is_admin: true },
      { username: REGULAR_USER.username, is_admin: false },
    ]));
  });

  it('rejects a configured default username that does not exist', async () => {
    const { url } = await startWithConfig(
      { disable_login: true, default_username: 'missing-user' },
      configPath => ['-c', configPath],
    );
    const response = await fetch(`${url}/api/library`);
    expect(response.status).toBe(401);
  });

  it('uses the proxy identity and preserves administrator authorization', async () => {
    const { url } = await startWithConfig(
      { auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '127.0.0.1' },
      configPath => [`--config=${configPath}`],
    );
    const noIdentity = await fetch(`${url}/api/library`);
    const unknownIdentity = await fetch(`${url}/api/library`, { headers: { 'X-Auth-User': 'missing-user' } });
    const adminIdentity = await fetch(`${url}/api/admin/users`, { headers: { 'X-Auth-User': TEST_USER.username } });
    const regularIdentity = await fetch(`${url}/api/admin/users`, { headers: { 'X-Auth-User': REGULAR_USER.username } });
    expect(noIdentity.status).toBe(401);
    expect(unknownIdentity.status).toBe(401);
    expect(adminIdentity.status).toBe(200);
    expect(regularIdentity.status).toBe(403);
  });

  it('ignores the proxy identity from other addresses', async () => {
    const { url } = await startWithConfig({ auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '192.0.2.0/24' });
    const response = await fetch(`${url}/api/library`, { headers: { 'X-Auth-User': TEST_USER.username } });
    expect(response.status).toBe(401);
  });

  it('keeps other sites out when users are known without a login', async () => {
    const identity = { 'X-Auth-User': TEST_USER.username };
    for (const [settings, headers] of [
      [{ disable_login: true, default_username: TEST_USER.username }, {}],
      [{ auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '127.0.0.1' }, identity],
    ] as const) {
      const { url } = await startWithConfig(settings);
      const users = `${url}/api/admin/users`;
      const from = (origin: string, init: RequestInit = {}) => fetch(init.method === 'DELETE' ? `${users}/${REGULAR_USER.username}` : users, { ...init, headers: { ...headers, Origin: origin } });
      expect((await from('https://evil.example')).headers.has('access-control-allow-origin')).toBe(false);
      expect((await from('https://evil.example', { method: 'OPTIONS' })).headers.has('access-control-allow-origin')).toBe(false);
      expect((await from('https://evil.example', { method: 'DELETE' })).status).toBe(403);
      expect((await from(url, { method: 'DELETE' })).status).toBe(204);
      await server?.close();
    }
  });

  it('scopes login cookies to the configured reverse-proxy base URL', async () => {
    const { url } = await startWithConfig({ base_url: '/mango' });
    const response = await fetch(`${url}/api/login`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(TEST_USER),
    });
    expect(response.status).toBe(200);
    expect(response.headers.get('set-cookie')).toMatch(/(?:^|;\s*)Path=\/mango\/(?:;|$)/);
  });

  it('keeps redirects and page links under the configured base URL', async () => {
    server = await startServer({ libraryPath: inject('libraryPath'), settings: { base_url: '/mango' } });
    const { url } = server;
    const cookies = new Map<string, string>();
    // A reverse proxy strips the prefix, so requests reach the server without it.
    const request = async (path: string, init: RequestInit = {}) => {
      const response = await fetch(url + path, { redirect: 'manual', ...init, headers: { Cookie: [...cookies.values()].join('; ') } });
      for (const header of response.headers.getSetCookie()) cookies.set(header.split('=')[0], header.split(';')[0]);
      return response;
    };
    const login = (username: string, password: string) =>
      request('/login', { method: 'POST', body: new URLSearchParams({ username, password }) });

    expect((await request('/library')).headers.get('location')).toBe('/mango/login');
    expect((await login('nobody', 'wrong')).headers.get('location')).toBe('/mango/login');
    const accepted = await login(TEST_USER.username, TEST_USER.password);
    expect(accepted.headers.get('location')).toBe('/mango/library');

    let titles: Catalog['titles'] = [];
    await expect.poll(async () => {
      ({ titles } = await (await request('/api/library')).json() as Catalog);
      return titles.length;
    }, { timeout: 10000 }).toBeGreaterThan(0);
    const book = `/book/${titles[0].id}`;
    const entry = `${titles[0].id}/${titles[0].entries[0].id}`;
    expect((await request(`/reader/${entry}`)).headers.get('location')).toBe(`/mango/reader/${entry}/1`);

    for (const page of [
      '/login', '/', '/library', '/library/entries?q=vol', '/tags', '/change-password', '/missing-page',
      book, `${book}/sheet`, `${book}/options`, `/book/${entry}/options`, `/reader/${entry}/1`,
      '/admin', '/admin/storage', '/admin/missing', '/admin/user', '/admin/user/edit', '/debug/cache',
    ]) {
      const html = await (await request(page)).text();
      const urls = [...html.matchAll(/="(?:(?:GET|POST|PUT|DELETE) )?(\/[^"]*)"/g)].map(match => match[1]);
      expect(urls, page).not.toHaveLength(0);
      expect(urls.filter(link => !link.startsWith('/mango/')), page).toEqual([]);
    }
  });
});
