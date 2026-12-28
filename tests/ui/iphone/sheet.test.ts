import type { Locator } from '@playwright/test';
import { expect, test } from '../fixtures';
import { titleByName } from '../../helpers/catalog';

/** Move one finger over an element. Playwright can tap, but not drag, on a touch screen. */
async function drag(target: Locator, from: number, to: number): Promise<void> {
  const x = 190;
  const send = (type: string, y: number) => {
    const touch = { identifier: 0, clientX: x, clientY: y };
    const touches = type === 'touchend' ? [] : [touch];
    return target.dispatchEvent(type, { touches, targetTouches: touches, changedTouches: [touch] });
  };
  await send('touchstart', from);
  for (let step = 1; step <= 5; step++) await send('touchmove', from + (to - from) * step / 5);
  await send('touchend', to);
}

test.describe('Sheet on a phone', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/library');
    await page.locator('#titles').getByRole('link', { name: 'Tall Tales' }).click();
    await expect(page.locator('#title-sheet').getByRole('heading')).toBeVisible();
  });

  test('closes when dragged down, but not by a small move', async ({ page }) => {
    const heading = page.locator('#title-sheet').getByRole('heading');
    await drag(heading, 400, 420);
    await expect(page.locator('#title-sheet')).toBeVisible();
    await expect(page.locator('#title-sheet .sheet')).not.toHaveAttribute('style', /translate/);
    await drag(heading, 400, 560);
    await expect(page.locator('#title-sheet')).toBeHidden();
    await expect(page).toHaveURL('/library');
  });

  test('becomes the title page when dragged up, and Back returns to it', async ({ page, user }) => {
    const { id } = await titleByName(user, 'Tall Tales');
    await drag(page.locator('#title-sheet').getByRole('heading'), 500, 300);
    await expect(page).toHaveURL(`/book/${id}`);
    await page.goBack();
    await expect(page.locator('#title-sheet').getByRole('heading')).toBeVisible();
  });
});

test('A sheet scrolled down scrolls back up before it closes', async ({ page, user }) => {
  await page.setViewportSize({ width: 393, height: 420 });
  const { id, entries } = await titleByName(user, 'Tall Tales');
  await page.goto(`/reader/${id}/${entries[0].id}`);
  await expect(page.locator('#pages')).toBeVisible();
  await page.mouse.click(190, 120);
  await page.locator('#controls').getByRole('button', { name: 'Settings' }).click();
  const sheet = page.getByRole('dialog', { name: 'Reading settings' });
  const body = sheet.locator('.sheet-body');
  await sheet.getByRole('button', { name: 'Page by page' }).click();
  await body.evaluate(element => { element.scrollTop = 100; });
  await drag(body, 200, 380);
  await expect(sheet).toBeVisible();
  await body.evaluate(element => { element.scrollTop = 0; });
  await drag(body, 200, 380);
  await expect(sheet).toBeHidden();
});
