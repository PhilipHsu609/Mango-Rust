import { randomUUID } from 'node:crypto';
import { type APIRequestContext, expect, type PlaywrightWorkerArgs, test as base } from '@playwright/test';
import { volumes } from './helpers/library';
import { ADMIN, READER, type ServerOptions, startServer, type TestServer } from './helpers/server';

export { expect };

export interface Options {
  /** The server of this worker. A file that changes it with `test.use` gets a worker of its own. */
  serverOptions: ServerOptions;
}

interface WorkerFixtures extends Options {
  server: TestServer;
  /** The API as an administrator. Redirects are not followed: they would hide a lost login. */
  admin: APIRequestContext;
  /** The API as a user without administrator rights. */
  reader: APIRequestContext;
}

interface TestFixtures {
  /** Start one more server for this test only. */
  launch: (options?: ServerOptions) => Promise<TestServer>;
  /** The API as a new administrator without any reading progress. */
  user: APIRequestContext;
}

export async function signIn(
  { request }: PlaywrightWorkerArgs['playwright'],
  server: TestServer,
  credentials: { username: string; password: string },
): Promise<APIRequestContext> {
  const api = await request.newContext({ baseURL: server.url, maxRedirects: 0 });
  await expect(await api.post('/api/login', { data: credentials })).toBeOK();
  return api;
}

export const test = base.extend<TestFixtures, WorkerFixtures>({
  serverOptions: [{ library: volumes }, { scope: 'worker', option: true }],
  server: [async ({ serverOptions }, use) => {
    const server = await startServer(serverOptions);
    await use(server);
    await server.close();
  }, { scope: 'worker' }],
  baseURL: ({ server }, use) => use(server.url),
  admin: [async ({ playwright, server }, use) => {
    const api = await signIn(playwright, server, ADMIN);
    await use(api);
    await api.dispose();
  }, { scope: 'worker' }],
  reader: [async ({ playwright, server }, use) => {
    const api = await signIn(playwright, server, READER);
    await use(api);
    await api.dispose();
  }, { scope: 'worker' }],

  launch: async ({}, use) => {
    const servers: TestServer[] = [];
    await use(async options => {
      const server = await startServer(options);
      servers.push(server);
      return server;
    });
    await Promise.all(servers.map(server => server.close()));
  },
  user: async ({ playwright, server, admin }, use) => {
    const credentials = { username: `user-${randomUUID()}`, password: 'some-password' };
    expect((await admin.post('/api/admin/users', { data: { ...credentials, is_admin: true } })).status()).toBe(201);
    const api = await signIn(playwright, server, credentials);
    await use(api);
    await api.dispose();
  },
});
