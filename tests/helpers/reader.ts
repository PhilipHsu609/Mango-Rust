import { type APIRequestContext, expect, type Page } from '@playwright/test';
import { book, entryByName } from './catalog';

export type BookName = 'Long' | 'Short' | 'Wide';
const FILES: Record<BookName, string> = {
  Long: '[Tall Tales] Long [English] [無修正]',
  Short: '[Tall Tales] Short',
  Wide: '[Tall Tales] Wide',
};

/** The reader, as its user sees it. */
export class Reader {
  readonly controls;
  readonly position;
  constructor(readonly page: Page, private readonly api: APIRequestContext) {
    this.controls = page.locator('#controls');
    this.position = page.locator('#page-number');
  }

  image(number: number) {
    return this.page.getByRole('img', { name: `Page ${number}`, exact: true });
  }

  async open(name: BookName, number?: number): Promise<void> {
    const { title, entry } = await entryByName(this.api, 'Tall Tales', FILES[name]);
    await this.page.goto(`/reader/${title.id}/${entry.id}${number ? `/${number}` : ''}`);
    await this.ready();
  }

  /** Wait until the sizes of all pages are known, which starts the scripts. */
  async ready(): Promise<void> {
    await expect(this.page.locator('#pages:visible, #single:visible')).toBeVisible();
  }

  async showControls(): Promise<void> {
    if (await this.controls.isVisible()) return;
    const { width, height } = this.page.viewportSize()!;
    await this.page.mouse.click(width / 2, height / 3);
    await expect(this.controls).toBeVisible();
  }

  async scrollTo(number: number): Promise<void> {
    await this.image(number).evaluate(image => image.scrollIntoView());
    await expect(this.position).toHaveText(new RegExp(`^${number} /`));
  }

  async seek(number: number): Promise<void> {
    await this.showControls();
    await this.controls.getByRole('slider', { name: 'Page' }).fill(String(number));
  }

  async exit(): Promise<void> {
    await this.showControls();
    await this.controls.getByRole('button', { name: 'Exit' }).click();
    await expect(this.page).not.toHaveURL(/\/reader\//);
  }

  /** The page the server has saved, and 0 for an unread book. */
  async savedPage(name: BookName): Promise<number> {
    const { title, entry } = await entryByName(this.api, 'Tall Tales', FILES[name]);
    const detail = await book(this.api, title.id, '?percentage=true');
    const index = detail.entries.findIndex(({ id }) => id === entry.id);
    return Math.round(detail.entry_percentages![index] * entry.pages);
  }
}
