import { execFile } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readdir, rm, stat, utimes, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';
import { crc32, deflateSync } from 'node:zlib';

/** A gray PNG image. */
export function png(width: number, height: number, shade = 128): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const [length, checksum] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    checksum.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, checksum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8; // bits per pixel
  const rows = Buffer.alloc((width + 1) * height, shade);
  for (let row = 0; row < height; row++) rows[row * (width + 1)] = 0; // no row filter
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(rows)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** Write a ZIP archive with these pages, named 001.png and so on. */
export async function writeArchive(file: string, pages: Buffer[]): Promise<void> {
  const directory = await mkdtemp(path.join(tmpdir(), 'mango-test-pages-'));
  try {
    const names = pages.map((_, index) => `${String(index + 1).padStart(3, '0')}.png`);
    await Promise.all(pages.map((page, index) => writeFile(path.join(directory, names[index]), page)));
    await mkdir(path.dirname(file), { recursive: true });
    await promisify(execFile)('zip', ['-q', '-j', path.resolve(file), ...names], { cwd: directory });
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}

/** Write titles with this many ten-page volumes each, named like "Title Vol.01.zip". */
export async function writeVolumes(library: string, titles: Record<string, number>): Promise<void> {
  let first: string | undefined;
  for (const [title, volumes] of Object.entries(titles)) {
    await mkdir(path.join(library, title));
    for (let volume = 1; volume <= volumes; volume++) {
      const file = path.join(library, title, `${title} Vol.${String(volume).padStart(2, '0')}.zip`);
      if (first) await copyFile(first, file);
      else await writeArchive(first = file, Array(10).fill(png(2, 2)));
    }
  }
}

/** The library of the API tests: seven titles with five volumes each. */
export async function volumes(library: string): Promise<void> {
  const names = ['Alpha', 'Beta', 'Charlie', 'Delta', 'Echo', 'Foxtrot', 'Golf'];
  await writeVolumes(library, Object.fromEntries(names.map(name => [`Test Manga ${name}`, 5])));

  // "Date added" is the ctime in whole seconds, and titles whose files straddle a
  // second can split into two "recently added" cards. Give every file the same one.
  const files = (await readdir(library, { recursive: true })).filter(file => file.endsWith('.zip')).map(file => path.join(library, file));
  const seconds = async () => new Set(await Promise.all(files.map(async file => Math.floor((await stat(file)).ctimeMs / 1000))));
  while ((await seconds()).size > 1) {
    const now = new Date();
    await Promise.all(files.map(file => utimes(file, now, now)));
  }
}

const PAGE = png(800, 1200);
const pages = (count: number) => Array.from({ length: count }, (_, index) => png(800, 1200, 60 + index * 4));

/**
 * The library of the browser tests, with pages of a realistic size. "Wide" has a
 * scan of two pages as page 6. Enough other titles come first to scroll past.
 */
export async function books(library: string): Promise<void> {
  const book = (title: string, name: string, content: Buffer[]) => writeArchive(path.join(library, title, `${name}.zip`), content);
  await book('Tall Tales', '[Tall Tales] Long [English] [無修正]', pages(30));
  await book('Tall Tales', '[Tall Tales] Short', pages(3));
  await book('Tall Tales', '[Tall Tales] Wide', pages(10).with(5, png(1600, 1200)));
  await book('Solo Work', 'Only', pages(3));
  await book('Damaged', 'Good', pages(2));
  await writeFile(path.join(library, 'Damaged', 'Bad.zip'), 'not an archive');
  for (let number = 10; number < 40; number++) {
    await mkdir(path.join(library, `Filler ${number}`, 'Book'), { recursive: true });
    await writeFile(path.join(library, `Filler ${number}`, 'Book', '1.png'), PAGE);
  }
}
