import { expect, test as base } from '../fixtures';
import { Reader } from '../../helpers/reader';

const test = base.extend<{ reading: Reader; settings: Record<string, string>; shown: () => Promise<number[]> }>({
  /** Reading settings as an earlier visit has stored them. */
  settings: [{}, { option: true }],
  reading: async ({ page, user, settings }, use) => {
    await page.addInitScript(stored => {
      for (const [key, value] of Object.entries(stored)) if (localStorage.getItem(key) === null) localStorage.setItem(key, value);
    }, { mode: 'paged', enableFlipAnimation: 'false', ...settings });
    await use(new Reader(page, user));
  },
  /** The numbers of the loaded pages on the screen, from left to right. */
  shown: ({ page }, use) => use(() => page.locator('#single img').evaluateAll(images => images
    .filter(image => (image as HTMLImageElement).naturalWidth > 0)
    .sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left)
    .map(image => Number((image as HTMLImageElement).alt.replace('Page ', ''))))),
});

test.describe('Reader page by page', () => {
  test('turns pages with the keys and at the sides of the window', async ({ page, reading, shown }) => {
    await reading.open('Long');
    await page.keyboard.press('ArrowRight');
    await expect.poll(shown).toEqual([2]);
    await page.mouse.click(1300, 400);
    await expect.poll(shown).toEqual([3]);
    await page.mouse.click(100, 400);
    await expect.poll(shown).toEqual([2]);
    await page.keyboard.press('ArrowLeft');
    await expect.poll(shown).toEqual([1]);
    await page.keyboard.press('ArrowLeft');
    await expect.poll(shown).toEqual([1]);
  });

  test('saves a page that was turned to right before leaving', async ({ page, reading }) => {
    await reading.open('Long', 3);
    await page.keyboard.press('ArrowRight');
    await reading.exit();
    expect(await reading.savedPage('Long')).toBe(4);
  });

  test('keeps the settings for the next visit', async ({ page, reading, shown }) => {
    await reading.open('Wide', 2);
    await reading.showControls();
    await reading.controls.getByRole('button', { name: 'Settings' }).click();
    const sheet = page.getByRole('dialog', { name: 'Reading settings' });
    await expect(sheet.getByLabel('First page alone')).toBeHidden();
    await sheet.getByLabel('Double pages').check();
    await expect(sheet.getByLabel('First page alone')).toBeChecked();
    await expect.poll(shown).toEqual([2, 3]);
    await page.reload();
    await expect.poll(shown).toEqual([2, 3]);
  });

  test('fits a page into the window with the chosen spacing', async ({ page, reading, shown }) => {
    await page.addInitScript(() => localStorage.setItem('margin', '20'));
    await reading.open('Long', 2);
    await expect.poll(shown).toEqual([2]);
    const { y, height } = (await reading.image(2).boundingBox())!;
    expect([y, Math.round(height)]).toEqual([20, 860]);
  });
});

test.describe('Reader with double pages', () => {
  test.use({ settings: { doublePages: 'true' } });

  test('pairs the pages, but not the cover or a wide page, and finishes the book', async ({ page, reading, shown }) => {
    await reading.open('Wide');
    const pairs = [[1], [2, 3], [4, 5], [6], [7, 8], [9, 10]];
    for (const pair of pairs) {
      await expect.poll(shown).toEqual(pair);
      await expect(reading.position).toHaveText(`${pair.join('–')} / 10`);
      if (pair[0] !== 9) await page.keyboard.press('ArrowRight');
    }
    await expect.poll(() => reading.savedPage('Wide')).toBe(10);
    for (const pair of pairs.toReversed().slice(1)) {
      await page.keyboard.press('ArrowLeft');
      await expect.poll(shown).toEqual(pair);
    }
  });

  test('shows the end after the last pair', async ({ page, reading, shown }) => {
    await reading.open('Wide', 9);
    await expect.poll(shown).toEqual([9, 10]);
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('dialog', { name: /Finished/ })).toBeVisible();
  });

  test('saves the first page of a pair, so another device does not skip it', async ({ reading, shown }) => {
    await reading.open('Wide');
    await reading.seek(5);
    await expect.poll(shown).toEqual([4, 5]);
    await reading.exit();
    expect(await reading.savedPage('Wide')).toBe(4);
  });

  test('puts the chosen spacing between the pages', async ({ page, reading, shown }) => {
    await page.addInitScript(() => localStorage.setItem('margin', '20'));
    await reading.open('Wide', 2);
    await expect.poll(shown).toEqual([2, 3]);
    const [left, right] = [(await reading.image(2).boundingBox())!, (await reading.image(3).boundingBox())!];
    expect(Math.round(right.x - left.x - left.width)).toBe(20);
  });

  test('shows single pages while the window is taller than wide', async ({ page, reading, shown }) => {
    await reading.open('Wide', 2);
    await expect.poll(shown).toEqual([2, 3]);
    await page.setViewportSize({ width: 800, height: 1000 });
    await expect.poll(shown).toEqual([2]);
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect.poll(shown).toEqual([2, 3]);
  });

  test.describe('from right to left', () => {
    test.use({ settings: { doublePages: 'true', enableRightToLeft: 'true' } });
    test('mirrors the pairs and the direction', async ({ page, reading, shown }) => {
      await reading.open('Wide');
      for (const pair of [[3, 2], [5, 4], [6]]) {
        await page.keyboard.press('ArrowLeft');
        await expect.poll(shown).toEqual(pair);
      }
      await page.keyboard.press('ArrowRight');
      await expect.poll(shown).toEqual([5, 4]);
    });
  });

  test.describe('without a cover', () => {
    test.use({ settings: { doublePages: 'true', coverAlone: 'false' } });
    test('pairs from the first page', async ({ page, reading, shown }) => {
      await reading.open('Wide');
      for (const pair of [[1, 2], [3, 4], [5], [6], [7, 8]]) {
        await expect.poll(shown).toEqual(pair);
        await page.keyboard.press('ArrowRight');
      }
    });
  });
});
