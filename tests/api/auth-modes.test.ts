import type { CatalogTitle } from '../helpers/catalog';
import { ADMIN, READER } from '../helpers/server';
import { volumes } from '../helpers/library';
import { expect, test } from '../fixtures';

// The configuration file wins over the environment.
const env = { PORT: '1' };

test.describe('configured authentication modes', () => {
  test('uses the configured default user and its administrator role when login is disabled', async ({ launch }) => {
    const { url } = await launch({ env, settings: { disable_login: true, default_username: ADMIN.username } });
    const response = await fetch(`${url}/api/admin/users`);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual(expect.arrayContaining([
      { username: ADMIN.username, is_admin: true },
      { username: READER.username, is_admin: false },
    ]));
  });

  test('rejects a configured default username that does not exist', async ({ launch }) => {
    const { url } = await launch({
      env,
      settings: { disable_login: true, default_username: 'missing-user' },
      configArgs: configPath => ['-c', configPath],
    });
    const response = await fetch(`${url}/api/library`);
    expect(response.status).toBe(401);
  });

  test('uses the proxy identity and preserves administrator authorization', async ({ launch }) => {
    const { url } = await launch({
      env,
      settings: { auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '127.0.0.1' },
      configArgs: configPath => [`--config=${configPath}`],
    });
    const noIdentity = await fetch(`${url}/api/library`);
    const unknownIdentity = await fetch(`${url}/api/library`, { headers: { 'X-Auth-User': 'missing-user' } });
    const adminIdentity = await fetch(`${url}/api/admin/users`, { headers: { 'X-Auth-User': ADMIN.username } });
    const regularIdentity = await fetch(`${url}/api/admin/users`, { headers: { 'X-Auth-User': READER.username } });
    expect(noIdentity.status).toBe(401);
    expect(unknownIdentity.status).toBe(401);
    expect(adminIdentity.status).toBe(200);
    expect(regularIdentity.status).toBe(403);
  });

  test('ignores the proxy identity from other addresses', async ({ launch }) => {
    const { url } = await launch({ env, settings: { auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '192.0.2.0/24' } });
    const response = await fetch(`${url}/api/library`, { headers: { 'X-Auth-User': ADMIN.username } });
    expect(response.status).toBe(401);
  });

  test('keeps other sites out when users are known without a login', async ({ launch }) => {
    const identity = { 'X-Auth-User': ADMIN.username };
    for (const [settings, headers] of [
      [{ disable_login: true, default_username: ADMIN.username }, {}],
      [{ auth_proxy_header_name: 'X-Auth-User', auth_proxy_addresses: '127.0.0.1' }, identity],
    ] as const) {
      const { url } = await launch({ env, settings });
      const users = `${url}/api/admin/users`;
      const from = (origin: string, init: RequestInit = {}) => fetch(init.method === 'DELETE' ? `${users}/${READER.username}` : users, { ...init, headers: { ...headers, Origin: origin } });
      expect((await from('https://evil.example')).headers.has('access-control-allow-origin')).toBe(false);
      expect((await from('https://evil.example', { method: 'OPTIONS' })).headers.has('access-control-allow-origin')).toBe(false);
      expect((await from('https://evil.example', { method: 'DELETE' })).status).toBe(403);
      expect((await from(url, { method: 'DELETE' })).status).toBe(204);
    }
  });

  test('scopes login cookies to the configured reverse-proxy base URL', async ({ launch }) => {
    const { url } = await launch({ env, settings: { base_url: '/mango' } });
    const response = await fetch(`${url}/api/login`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(ADMIN),
    });
    expect(response.status).toBe(200);
    expect(response.headers.get('set-cookie')).toMatch(/(?:^|;\s*)Path=\/mango\/(?:;|$)/);
  });

  test('keeps redirects and page links under the configured base URL', async ({ launch }) => {
    const { url } = await launch({ library: volumes, settings: { base_url: '/mango' } });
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
    const accepted = await login(ADMIN.username, ADMIN.password);
    expect(accepted.headers.get('location')).toBe('/mango/library');

    const { titles } = await (await request('/api/library')).json() as { titles: CatalogTitle[] };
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
