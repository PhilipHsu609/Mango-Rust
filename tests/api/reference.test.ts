import { expect, test } from '../fixtures';

test.describe('API reference authorization', () => {
  test('retains distinct Mango authentication responses for the reference surfaces', async ({ request }) => {
    const page = await request.get('/api', { maxRedirects: 0 });
    expect(page.status()).toBe(401);
    expect(await page.text()).toBe('Unauthorized');
    const spec = await request.get('/openapi.json', { maxRedirects: 0 });
    expect(spec.status()).toBe(303);
    expect(spec.headers()['location']).toBe('/login');
  });

  test('allows an authenticated reader to access both reference surfaces', async ({ reader }) => {
    const page = await reader.get('/api');
    expect(page.status()).toBe(200);
    expect(page.headers()['content-type']).toContain('text/html');
    const spec = await reader.get('/openapi.json');
    expect(spec.status()).toBe(200);
    expect(spec.headers()['content-type']).toContain('application/json');
  });
});
