import { expect, test } from '../fixtures';
import { TITLE_NAMES } from '../helpers/catalog';
import { ADMIN } from '../helpers/server';

async function expectCatalog(response: Response) {
  expect(response.status).toBe(200);
  expect(response.headers.get('content-type')).toContain('application/json');
  const library = await response.json();
  expect(library.titles.map((title: { title: string }) => title.title)).toEqual(TITLE_NAMES);
}

test.describe('Auth API', () => {
  test.describe('POST /login', () => {
    test('valid credentials sets session cookie and redirects to home', async ({ server }) => {
      const response = await fetch(`${server.url}/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ username: 'testuser', password: 'testpass123' }),
        redirect: 'manual',
      });

      expect(response.status).toBe(303);
      expect(response.headers.get('set-cookie')).toContain('mango-sessid-');
      expect(response.headers.get('set-cookie')).toMatch(/(?:^|;\s*)Path=\/(?:;|$)/);
      expect(response.headers.get('location')).toBe('/');
      const cookie = response.headers.get('set-cookie')!.split(';')[0];
      await expectCatalog(await fetch(`${server.url}/api/library`, { headers: { Cookie: cookie } }));
    });

    test('returns a browser user to the protected path after login', async ({ server }) => {
      const protectedResponse = await fetch(`${server.url}/library?sort=title`, {
        redirect: 'manual',
      });
      expect(protectedResponse.status).toBe(303);
      expect(protectedResponse.headers.get('location')).toBe('/login');
      const returnCookie = protectedResponse.headers.get('set-cookie')?.split(';')[0];
      expect(returnCookie).toContain('mango-return-');

      const loginResponse = await fetch(`${server.url}/login`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/x-www-form-urlencoded',
          Cookie: returnCookie ?? '',
        },
        body: new URLSearchParams({ username: 'testuser', password: 'testpass123' }),
        redirect: 'manual',
      });

      expect(loginResponse.status).toBe(303);
      expect(loginResponse.headers.get('location')).toBe('/library');
      const cookies = loginResponse.headers.getSetCookie();
      expect(cookies.find((cookie) => cookie.startsWith('mango-return-'))).toContain('Max-Age=0');
      const renewedCookie = cookies.find((cookie) => cookie.startsWith('mango-sessid-'))!.split(';')[0];
      await expectCatalog(await fetch(`${server.url}/api/library`, { headers: { Cookie: renewedCookie } }));

      const secondLoginResponse = await fetch(`${server.url}/login`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/x-www-form-urlencoded',
          Cookie: renewedCookie,
        },
        body: new URLSearchParams({ username: 'testuser', password: 'testpass123' }),
        redirect: 'manual',
      });
      expect(secondLoginResponse.headers.get('location')).toBe('/');
    });


    test('invalid and missing credentials redirect to login without a session', async ({ server }) => {
      for (const body of [
        new URLSearchParams({ username: 'testuser', password: 'wrongpassword' }),
        new URLSearchParams({}),
      ]) {
        const response = await fetch(`${server.url}/login`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
          body,
          redirect: 'manual',
        });

        expect(response.status).toBe(303);
        expect(response.headers.get('location')).toBe('/login');
        expect(response.headers.get('set-cookie')).toBeNull();
      }
    });
  });

  test.describe('POST /api/login', () => {
    test('returns Mango login JSON and a Mango-named session cookie', async ({ server }) => {
      const response = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: 'testuser', password: 'testpass123' }),
      });

      expect(response.status).toBe(200);
      expect(await response.json()).toMatchObject({
        success: true,
        session_id: expect.any(String),
        is_admin: true,
      });
      expect(response.headers.get('set-cookie')).toContain('mango-sessid-');
      const cookie = response.headers.get('set-cookie')!.split(';')[0];
      await expectCatalog(await fetch(`${server.url}/api/library`, { headers: { Cookie: cookie } }));
    });

    test('renews a year-long session when an authenticated user reads the API', async ({ server }) => {
      const loginResponse = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: 'testuser', password: 'testpass123' }),
      });
      expect(loginResponse.status).toBe(200);
      const loginCookie = loginResponse.headers.get('set-cookie');
      const sessionCookie = loginCookie?.split(';')[0];

      const readResponse = await fetch(`${server.url}/api/library`, {
        headers: { Cookie: sessionCookie ?? '' },
      });
      await expectCatalog(readResponse);
      const renewedCookie = readResponse.headers.get('set-cookie');
      expect(renewedCookie).not.toBeNull();
      expect(renewedCookie?.split(';')[0]).toBe(sessionCookie);

      for (const cookie of [loginCookie, renewedCookie]) {
        const maxAge = Number(cookie?.match(/(?:^|;\s*)Max-Age=(\d+)/)?.[1]);
        expect(maxAge).toBeGreaterThan(365 * 24 * 60 * 60 - 60);
        expect(maxAge).toBeLessThanOrEqual(365 * 24 * 60 * 60);
      }
    });

    test('returns Mango login errors for invalid credentials', async ({ server }) => {
      const response = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: 'testuser', password: 'wrongpassword' }),
      });

      expect(response.status).toBe(403);
      expect(await response.json()).toEqual({
        success: false,
        error: 'Nil assertion failed',
      });
      expect(response.headers.get('set-cookie')).toBeNull();
    });

    test('accepts Bearer session IDs on protected API routes', async ({ server }) => {
      const loginResponse = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: 'testuser', password: 'testpass123' }),
      });
      expect(loginResponse.status).toBe(200);
      const { session_id: sessionId } = await loginResponse.json();

      const response = await fetch(`${server.url}/api/library`, {
        headers: { Authorization: `Bearer ${sessionId}` },
      });

      await expectCatalog(response);
    });

    test('accepts Basic credentials on protected non-OPDS routes', async ({ server }) => {
      const credentials = Buffer.from('testuser:testpass123').toString('base64');

      const response = await fetch(`${server.url}/api/library`, {
        headers: { Authorization: `Basic ${credentials}` },
      });

      await expectCatalog(response);
      expect(response.headers.get('set-cookie')).toContain('mango-sessid-');
      const cookie = response.headers.get('set-cookie')!.split(';')[0];
      await expectCatalog(await fetch(`${server.url}/api/library`, { headers: { Cookie: cookie } }));
    });

    test('gives a valid session priority over Basic credentials', async ({ server }) => {
      const loginResponse = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: 'testuser', password: 'testpass123' }),
      });
      const sessionCookie = loginResponse.headers.get('set-cookie')?.split(';')[0];
      const credentials = Buffer.from('testuser2:testpass123').toString('base64');

      const response = await fetch(`${server.url}/api/admin/users`, {
        headers: {
          Cookie: sessionCookie ?? '',
          Authorization: `Basic ${credentials}`,
        },
      });

      expect(response.status).toBe(200);
      expect(await response.json()).toContainEqual({ username: 'testuser', is_admin: true });
    });
  });

  test.describe('GET /login', () => {
    test('returns login page HTML', async ({ server }) => {
      const response = await fetch(`${server.url}/login`);

      expect(response.status).toBe(200);
      expect(response.headers.get('content-type')).toContain('text/html');

      const body = await response.text();
      expect(body).toContain('name="username"');
      expect(body).toContain('name="password"');
    });
  });

  test.describe('GET /logout', () => {
    test('clears session and redirects to login page', async ({ server }) => {
      const loggedIn = await fetch(`${server.url}/api/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(ADMIN),
      });
      const sessionCookie = loggedIn.headers.get('set-cookie')!.split(';')[0];
      await expectCatalog(await fetch(`${server.url}/api/library`, { headers: { Cookie: sessionCookie } }));

      const response = await fetch(`${server.url}/logout`, {
        headers: { Cookie: sessionCookie },
        redirect: 'manual',
      });

      expect(response.status).toBe(303);
      expect(response.headers.get('location')).toBe('/login');

      // Verify old session is actually invalidated
      const verifyResponse = await fetch(`${server.url}/api/library`, {
        headers: { Cookie: sessionCookie },
        redirect: 'manual',
      });
      expect(verifyResponse.status).toBe(401);
    });

    test('redirects to login even without session', async ({ server }) => {
      const response = await fetch(`${server.url}/logout`, {
        redirect: 'manual',
      });

      expect(response.status).toBe(303);
      expect(response.headers.get('location')).toBe('/login');
    });
  });

  test.describe('Protected routes', () => {
    test('unauthenticated API requests return Mango 401 responses', async ({ server }) => {
      const response = await fetch(`${server.url}/api/library`, {
        redirect: 'manual',
      });

      expect(response.status).toBe(401);
      expect(await response.text()).toBe('Unauthorized');
    });


    test('unauthenticated request to home page redirects to login', async ({ server }) => {
      const response = await fetch(`${server.url}/`, {
        redirect: 'manual',
      });

      expect(response.status).toBe(303);
      expect(response.headers.get('location')).toBe('/login');
    });

    test('authenticated request to home page succeeds', async ({ admin }) => {
      const response = await admin.get('/');

      expect(response.status()).toBe(200);
      expect(response.headers()['content-type']).toContain('text/html');
    });
  });

  test.describe('Browser error pages', () => {
    test('renders Mango-style HTML for a missing browser title', async ({ admin }) => {
      const response = await admin.get('/book/nonexistent-id');

      expect(response.status()).toBe(404);
      expect(response.headers()['content-type']).toContain('text/html');
    });
    test('escapes error details before rendering them as HTML', async ({ admin }) => {
      const payload = '<script>alert(1)</script>';
      const response = await admin.get(`/book/${encodeURIComponent(payload)}`);
      const html = await response.text();

      expect(response.status()).toBe(404);
      expect(html).toContain('&lt;script&gt;alert(1)&lt;/script&gt;');
      expect(html).not.toContain(payload);
    });

  });

  test.describe('Admin routes', () => {
    test('non-admin user gets 403 on /admin', async ({ reader }) => {
      const response = await reader.get('/admin');

      expect(response.status()).toBe(403);
      expect(response.headers()['content-type']).toContain('text/html');
    });

    test('admin user accesses /admin successfully', async ({ admin }) => {
      const response = await admin.get('/admin');

      expect(response.status()).toBe(200);
    });

    test('non-admin user gets 403 on /api/admin/users', async ({ reader }) => {
      const response = await reader.get('/api/admin/users');

      expect(response.status()).toBe(403);
    });

    test('admin user can access /api/admin/users', async ({ admin }) => {
      const response = await admin.get('/api/admin/users');

      expect(response.status()).toBe(200);
      expect(await response.json()).toContainEqual({ username: 'testuser', is_admin: true });
    });
  });

  test.describe('OPDS authentication (Basic Auth)', () => {
    test('unauthenticated request to /opds returns 401 with WWW-Authenticate', async ({ server }) => {
      const response = await fetch(`${server.url}/opds`, {
        redirect: 'manual',
      });

      expect(response.status).toBe(401);
      expect(response.headers.get('www-authenticate')).toContain('Basic');
    });

    test('valid basic auth credentials allows OPDS access', async ({ server }) => {
      const credentials = Buffer.from('testuser:testpass123').toString('base64');

      const response = await fetch(`${server.url}/opds`, {
        headers: { 'Authorization': `Basic ${credentials}` },
      });

      expect(response.status).toBe(200);
      expect(response.headers.get('content-type')).toMatch(/application\/(atom\+)?xml/);
    });

    test('invalid basic auth credentials returns 401', async ({ server }) => {
      const credentials = Buffer.from('testuser:wrongpassword').toString('base64');

      const response = await fetch(`${server.url}/opds`, {
        headers: { 'Authorization': `Basic ${credentials}` },
        redirect: 'manual',
      });

      expect(response.status).toBe(401);
    });
  });

  test.describe('Session persistence', () => {
    test('invalid session cookie is rejected', async ({ server }) => {
      const response = await fetch(`${server.url}/api/library`, {
        headers: { Cookie: `mango-sessid-${new URL(server.url).port}=invalid_session_token` },
        redirect: 'manual',
      });

      expect(response.status).toBe(401);
    });
  });

  for (const [path, type] of [
    ['/robots.txt', 'text/plain'],
    ['/favicon.ico', 'image/x-icon'],
    ['/manifest.json', 'application/json'],
  ]) {
    test(`serves ${path} without login`, async ({ server }) => {
      const response = await fetch(`${server.url}${path}`, { redirect: 'manual' });
      expect(response.status).toBe(200);
      expect(response.headers.get('content-type')).toContain(type);
      const original = await fetch(`${server.url}/static${path}`);
      expect(await response.arrayBuffer()).toEqual(await original.arrayBuffer());
    });
  }
});
