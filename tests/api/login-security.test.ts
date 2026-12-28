import { expect, test } from '../fixtures';
import { ADMIN, READER, type TestServer } from '../helpers/server';

// Passwords change and usernames get blocked here, so not on the shared server.
test.use({ serverOptions: {} });

test.describe('Login security', () => {
  let server: TestServer;
  test.beforeAll(({ server: own }) => { server = own; });

  const request = (path: string, cookie = '', init: RequestInit = {}) =>
    fetch(`${server.url}${path}`, { redirect: 'manual', ...init, headers: { ...init.headers, Cookie: cookie } });
  const json = (body: unknown): RequestInit =>
    ({ method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const login = (username: string, password: string, cookie = '') =>
    request('/api/login', cookie, json({ username, password }));
  const session = async (username: string, password: string, cookie = '') => {
    const response = await login(username, password, cookie);
    expect(response.status).toBe(200);
    return response.headers.get('set-cookie')!.split(';')[0];
  };
  const status = async (cookie: string) => (await request('/api/library', cookie)).status;

  test('gives visitors without a login no session', async () => {
    const name = (await session(ADMIN.username, ADMIN.password)).split('=')[0];
    for (const cookie of ['', `${name}=AAAAAAAAAAAAAAAAAAAAAA`]) {
      const response = await request('/library', cookie);
      expect(response.headers.get('location')).toBe('/login');
      for (const header of response.headers.getSetCookie()) {
        if (header.startsWith(name)) expect(header).toContain('Max-Age=0');
      }
    }
  });

  test('returns only to pages of this site after login', async () => {
    const start = await request('/tags/a%20b');
    const cookie = start.headers.get('set-cookie')!.split(';')[0];
    const name = cookie.split('=')[0];
    const target = async (value: string) => (await request('/login', value, {
      method: 'POST', body: new URLSearchParams({ ...ADMIN }),
    })).headers.get('location');
    expect(await target(cookie)).toBe('/tags/a%20b');
    for (const evil of ['//example.org', '/%5Cexample.org', 'https://example.org', '%2F%2Fexample.org']) {
      expect(await target(`${name}=${evil}`)).toBe('/');
    }
  });

  test('starts every login with a new session ID', async () => {
    const before = await session(READER.username, READER.password);
    const after = await session(READER.username, READER.password, before);
    expect(after).not.toBe(before);
    expect(await status(before)).toBe(401);
    expect(await status(after)).toBe(200);
  });

  test('ends other sessions on request and when the password changes', async () => {
    const { username, password } = READER;
    const mine = await session(username, password);
    const other = await session(username, password);
    expect((await request('/api/user/logout-other-devices', mine, { method: 'POST' })).status).toBe(200);
    expect([await status(mine), await status(other)]).toEqual([200, 401]);

    const again = await session(username, password);
    const changed = await request('/api/user/change-password', mine, json({ current_password: password, new_password: 'another-password' }));
    expect(changed.status).toBe(200);
    expect([await status(mine), await status(again)]).toEqual([200, 401]);

    // An admin sets a password: that user is logged out, the admin is not.
    const admin = await session(ADMIN.username, ADMIN.password);
    const edit = (user: string, admin_: boolean, value: string) => request(`/admin/user/edit/${user}`, admin, {
      method: 'POST', body: new URLSearchParams({ username: user, password: value, ...(admin_ ? { admin: 'on' } : {}) }),
    });
    expect((await edit(username, false, password)).headers.get('location')).toBe('/admin/user');
    expect([await status(mine), await status(admin)]).toEqual([401, 200]);
    const otherAdmin = await session(ADMIN.username, ADMIN.password);
    await edit(ADMIN.username, true, ADMIN.password);
    expect([await status(admin), await status(otherAdmin)]).toEqual([200, 401]);
  });

  test('refuses changes sent by other sites, also with a valid login', async () => {
    const admin = await session(ADMIN.username, ADMIN.password);
    const create = (username: string, headers: Record<string, string>) => request('/admin/user/edit', admin, {
      method: 'POST', body: new URLSearchParams({ username, password: 'some-password', admin: 'on' }), headers,
    });
    for (const headers of [
      { Origin: server.url.replace(/\d+$/, '1') },
      { Origin: 'null' },
      { Origin: server.url, 'Sec-Fetch-Site': 'same-site' },
    ] as Record<string, string>[]) {
      const refused = await create('intruder', headers);
      expect(refused.status).toBe(403);
      expect(await refused.text()).toContain('another site');
    }
    const users = async () => (await (await request('/api/admin/users', admin)).json()).map((user: { username: string }) => user.username);
    expect(await users()).not.toContain('intruder');

    expect((await create('invited', { Origin: server.url })).headers.get('location')).toBe('/admin/user');
    expect(await users()).toContain('invited');
  });

  test('lets clients on other sites use the API with their own session ID', async () => {
    const Origin = 'https://reader.example';
    const response = await request('/api/login', '', { ...json(ADMIN), headers: { 'Content-Type': 'application/json', Origin } });
    expect(response.status).toBe(200);
    const { session_id } = await response.json();
    const headers = { Origin, Authorization: `Bearer ${session_id}` };
    expect((await request('/api/user/logout-other-devices', '', { method: 'POST', headers })).status).toBe(200);
  });

  test('marks cookies as secure when the proxy was reached over HTTPS', async () => {
    for (const [protocol, secure] of [['https', true], ['http', false]] as const) {
      const response = await request('/api/login', '', { ...json(ADMIN), headers: { 'Content-Type': 'application/json', 'X-Forwarded-Proto': protocol } });
      expect(/; Secure(;|$)/.test(response.headers.get('set-cookie')!)).toBe(secure);
    }
  });

  // Last, because it leaves the usernames waiting.
  test('makes a username wait after repeated wrong passwords, however they are sent', async () => {
    for (const username of [ADMIN.username, 'no-such-user']) {
      const open = username === ADMIN.username ? await session(username, ADMIN.password) : '';
      const basic = { headers: { Authorization: `Basic ${Buffer.from(`${username}:wrong`).toString('base64')}` } };
      expect((await login(username, 'wrong')).status).toBe(403);
      expect((await login(username, 'wrong')).status).toBe(403);
      expect((await request('/api/library', '', basic)).status).toBe(401);
      for (let i = 0; i < 2; i++) {
        const form = await request('/login', '', { method: 'POST', body: new URLSearchParams({ username, password: 'wrong' }) });
        expect(form.headers.get('location')).toBe('/login');
      }

      expect((await login(username, ADMIN.password)).status).toBe(429);
      expect((await request('/api/library', '', basic)).status).toBe(429);
      const form = await request('/login', '', { method: 'POST', body: new URLSearchParams({ username, password: ADMIN.password }) });
      expect(form.headers.get('location')).toMatch(/^\/login\?wait=\d+$/);
      if (open) expect(await status(open)).toBe(200);
    }
    // Others can still log in.
    await session(READER.username, READER.password);
  });
});
