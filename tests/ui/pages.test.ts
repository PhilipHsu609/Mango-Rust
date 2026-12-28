import { expect, signIn, test } from './fixtures';
import { catalog, titleByName } from '../helpers/catalog';
import { writeVolumes } from '../helpers/library';
import { ADMIN } from '../helpers/server';

for (const path of [
  '/', '/library', '/tags', '/tags/shown', '/book/TITLE', '/admin', '/admin/user', '/admin/user/edit',
  '/admin/missing', '/admin/storage', '/debug/cache', '/change-password', '/book/missing',
]) {
  test(`${path} loads completely and fits the screen`, async ({ page, user }) => {
    const { id } = await titleByName(user, 'Tall Tales');
    await user.put(`/api/admin/tags/${id}/shown`);
    const failed: string[] = [];
    page.on('response', response => {
      if (response.status() >= 400 && !response.request().isNavigationRequest()) failed.push(`${response.status()} ${response.url()}`);
    });
    await page.goto(path.replace('TITLE', id));
    await page.waitForLoadState('networkidle');
    await expect(page.getByRole('heading', { level: 1 }).first()).toBeAttached();
    expect(failed).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
    // iPhones zoom into the page when a field with smaller text gets the focus.
    const small = await page.locator('input:not([type=radio], [type=checkbox], [type=range]), select, textarea')
      .evaluateAll(fields => fields.filter(field => parseFloat(getComputedStyle(field).fontSize) < 16).map(field => field.id));
    expect(small).toEqual([]);
  });
}

test('Home fits the screen with read books beyond its edge', async ({ page, user }) => {
  for (const title of (await catalog(user)).titles.filter(({ title }) => title.startsWith('Filler'))) {
    await expect(await user.put(`/api/progress/${title.id}/1?eid=${title.entries[0].id}`)).toBeOK();
  }
  await page.setViewportSize({ width: 390, height: 763 });
  await page.goto('/');
  const read = page.getByRole('region', { name: 'Recently added' }).getByRole('listitem').filter({ hasText: /Read$/ });
  await expect(read.last()).not.toBeInViewport();
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
});

test('Admin follows a scan and the thumbnail job to their end', async ({ context, launch, page, playwright }) => {
  // The job goes easy on the disk, about one book per second, so keep it short.
  const server = await launch({ library: directory => writeVolumes(directory, { Small: 2 }) });
  await context.addCookies((await (await signIn(playwright, server, ADMIN)).storageState()).cookies);
  await page.goto(`${server.url}/admin`);
  const scan = page.getByRole('button', { name: 'Scan for new files' });
  await scan.click();
  await expect(scan).toContainText(/1 titles in \d+\.\d s/);
  const thumbnails = page.getByRole('button', { name: 'Generate thumbnails' });
  await thumbnails.click();
  await expect(thumbnails).toContainText('Done', { timeout: 15000 });
});

test('Storage lists titles by size and finds them by name', async ({ page }) => {
  await page.goto('/admin/storage');
  const rows = page.locator('#storage-rows > li');
  await expect(rows.first()).toContainText('Tall Tales');
  await page.getByRole('searchbox').fill('solo');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Solo Work');
  await page.getByRole('searchbox').fill('no such title');
  await expect(page.getByText('No matching titles.')).toBeVisible();
});
