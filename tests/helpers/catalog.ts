import { type APIRequestContext, expect } from '@playwright/test';

export const TITLE_NAMES = [
  'Test Manga Alpha',
  'Test Manga Beta',
  'Test Manga Charlie',
  'Test Manga Delta',
  'Test Manga Echo',
  'Test Manga Foxtrot',
  'Test Manga Golf',
];

export interface CatalogEntry {
  id: string;
  title: string;
  pages: number;
  sort_title: string;
  display_name: string;
  cover_url: string;
}

export interface CatalogTitle {
  id: string;
  title: string;
  sort_title: string;
  display_name: string;
  cover_url: string;
  entries: CatalogEntry[];
  titles: CatalogTitle[];
  entry_percentages?: number[];
}

export function entryNames(title: string): string[] {
  return [1, 2, 3, 4, 5].map(volume => `${title} Vol.0${volume}`);
}

export async function catalog(api: APIRequestContext, query = ''): Promise<{ titles: CatalogTitle[] }> {
  const response = await api.get(`/api/library${query}`);
  expect(response.status()).toBe(200);
  return response.json();
}

export async function book(api: APIRequestContext, titleId: string, query = ''): Promise<CatalogTitle> {
  const response = await api.get(`/api/book/${titleId}${query}`);
  expect(response.status()).toBe(200);
  return response.json();
}

export async function titleByName(api: APIRequestContext, name: string): Promise<CatalogTitle> {
  const title = (await catalog(api)).titles.find(candidate => candidate.title === name);
  if (!title) throw new Error(`Title missing from the library: ${name}`);
  return title;
}

export async function entryByName(api: APIRequestContext, titleName: string, name: string): Promise<{ title: CatalogTitle; entry: CatalogEntry }> {
  const title = await titleByName(api, titleName);
  const entry = title.entries.find(candidate => candidate.title === name);
  if (!entry) throw new Error(`Entry missing from ${titleName}: ${name}`);
  return { title, entry };
}

export const entryByVolume = (api: APIRequestContext, title: string, volume = 1) => entryByName(api, title, entryNames(title)[volume - 1]);
