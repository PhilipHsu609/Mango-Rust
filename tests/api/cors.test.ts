import { expect, test } from '../fixtures';

const origin = 'https://reader.example';
const methods = ['HEAD', 'GET', 'PUT', 'POST', 'DELETE', 'OPTIONS'];
const headers = ['X-Requested-With', 'X-HTTP-Method-Override', 'Content-Type', 'Cache-Control', 'Accept', 'Authorization'];

function expectMangoCors(response: Response): void {
  expect(response.headers.get('access-control-allow-origin')).toBe('*');
  expect(response.headers.get('access-control-allow-methods')?.split(',').map((value) => value.trim()).sort()).toEqual([...methods].sort());
  expect(response.headers.get('access-control-allow-headers')?.split(',').map((value) => value.trim().toLowerCase()).sort()).toEqual(headers.map((value) => value.toLowerCase()).sort());
}

test.describe('Mango CORS and preflight contract', () => {
  for (const path of ['/api/library', '/api/no-such', '/uploads/no-such', '/img/no-such']) {
    test(`answers unauthenticated OPTIONS ${path} with an empty CORS response`, async ({ server }) => {
      const response = await fetch(`${server.url}${path}`, {
        method: 'OPTIONS',
        headers: {
          Origin: origin,
          'Access-Control-Request-Method': 'PUT',
          'Access-Control-Request-Headers': 'authorization,content-type',
        },
      });
      expect(response.status).toBe(200);
      expectMangoCors(response);
      expect(await response.text()).toBe('');
    });
  }

  test('applies preflight to path roots without requiring an Origin header', async ({ server }) => {
    for (const path of ['/api', '/uploads', '/img']) {
      const response = await fetch(`${server.url}${path}`, { method: 'OPTIONS' });
      expect(response.status).toBe(200);
      expectMangoCors(response);
      expect(await response.text()).toBe('');
    }
  });

  test('adds CORS headers to API responses even without Origin or authentication', async ({ server }) => {
    const unauthorized = await fetch(`${server.url}/api/library`);
    expect(unauthorized.status).toBe(401);
    expectMangoCors(unauthorized);

    const failedLogin = await fetch(`${server.url}/api/login`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{}',
    });
    expect(failedLogin.status).toBe(403);
    expectMangoCors(failedLogin);
  });

  test('does not apply CORS to ordinary pages, static assets, or non-matching preflights', async ({ server }) => {
    const ordinary = await fetch(`${server.url}/login`);
    const staticAsset = await fetch(`${server.url}/static/favicon.ico`);
    const unrelatedPreflight = await fetch(`${server.url}/login`, { method: 'OPTIONS' });
    const nearPrefix = await fetch(`${server.url}/apiary`, { method: 'OPTIONS' });
    expect(staticAsset.status).toBe(200);
    for (const response of [ordinary, staticAsset, unrelatedPreflight, nearPrefix]) {
      expect(response.headers.has('access-control-allow-origin')).toBe(false);
    }
  });

  test('gives the archive entry delete routes no CORS, so other sites cannot send a delete', async ({ server }) => {
    const preflight = await fetch(`${server.url}/api/admin/entry-delete/title/entry`, {
      method: 'OPTIONS',
      headers: { Origin: origin, 'Access-Control-Request-Method': 'DELETE' },
    });
    expect(preflight.headers.has('access-control-allow-origin')).toBe(false);
    const missing = await fetch(`${server.url}/api/admin/entries/missing`, {
      method: 'OPTIONS',
      headers: { Origin: origin, 'Access-Control-Request-Method': 'DELETE' },
    });
    expectMangoCors(missing);
  });
});
