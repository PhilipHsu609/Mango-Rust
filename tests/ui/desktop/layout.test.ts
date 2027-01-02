import type { Locator } from '@playwright/test';
import { expect, test } from '../fixtures';

test.describe('Rows on Home', () => {
  let row: Locator;
  const position = () => row.evaluate(element => Math.round(element.scrollLeft));

  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    row = page.getByRole('region', { name: 'Recently added' }).getByRole('list');
    await expect(row).toBeVisible();
  });

  test('scroll with the mouse wheel and leave the wheel to the page at their end', async ({ page }) => {
    // Too low for all of Home, so that the page can scroll as well.
    await page.setViewportSize({ width: 1440, height: 600 });
    await row.hover();
    const top = await page.evaluate(() => scrollY);
    await page.mouse.wheel(0, 100);
    await expect.poll(position).toBe(200);
    expect(await page.evaluate(() => scrollY)).toBe(top);

    const end = await row.evaluate(element => element.scrollWidth - element.clientWidth);
    await page.mouse.wheel(0, 10000);
    await expect.poll(position).toBe(end);
    expect(await page.evaluate(() => scrollY)).toBe(top);

    await page.waitForTimeout(400); // the wheel rests
    await page.mouse.wheel(0, 100);
    await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(top);
    expect(await position()).toBe(end);
  });

  test('follow a held mouse without opening the book under it', async ({ page }) => {
    const card = (await row.getByRole('link').nth(4).boundingBox())!;
    const [x, y] = [card.x + card.width / 2, card.y + 50];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x - 300, y + 10, { steps: 5 });
    expect(await position()).toBe(300);
    await page.mouse.move(x - 100, y, { steps: 5 });
    await page.mouse.up();
    expect(await position()).toBe(100);
    await page.mouse.move(x, y);
    expect(await position()).toBe(100);
    await expect(page).toHaveURL('/');

    // A plain click still opens it, a book or a title with several new ones.
    await row.getByRole('link').nth(4).click();
    await expect(page).toHaveURL(/\/reader\/|#title=/);
  });
});

test('covers use the full width of a large window', async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1300 });
  await page.goto('/library');
  const edges = await page.locator('#titles .cover').evaluateAll(covers => covers.map(cover => cover.getBoundingClientRect()).map(({ left, right }) => [left, right]));
  expect(Math.min(...edges.map(([left]) => left))).toBeLessThan(100);
  expect(Math.max(...edges.map(([, right]) => right))).toBeGreaterThan(2460);

  await page.goto('/');
  for (const row of await page.locator('.row-cards').all()) {
    expect(await row.evaluate(element => element.scrollWidth - element.clientWidth)).toBeGreaterThan(0);
    expect((await row.boundingBox())!.width).toBeGreaterThan(2500);
  }
});
