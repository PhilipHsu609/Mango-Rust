import type { APIRequestContext } from '@playwright/test';
import { expect, signIn, test } from '../fixtures';

const list = async (api: APIRequestContext) => (await api.get('/api/admin/users')).json();

test.describe('User administration API', () => {
  const PASSWORD = 'valid-password';
  const create = async (admin: APIRequestContext, username: string, is_admin = false) => {
    const response = await admin.post('/api/admin/users', { data: { username, password: PASSWORD, is_admin } });
    expect(response.status()).toBe(201);
  };

  test('lists the seeded users and their roles', async ({ admin }) => {
    const response = await admin.get('/api/admin/users');
    expect(response.status()).toBe(200);
    expect(await response.json()).toEqual(expect.arrayContaining([
      { username: 'testuser', is_admin: true },
      { username: 'testuser2', is_admin: false },
    ]));
  });

  test('deletes a user with the Mango success body and removes its login', async ({ admin, request }) => {
    const username = 'users-delete-response';
    await create(admin, username);
    const response = await admin.delete(`/api/admin/user/delete/${username}`);
    expect(response.status()).toBe(200);
    expect(await response.json()).toEqual({ success: true });
    expect(await list(admin)).not.toContainEqual({ username, is_admin: false });
    expect((await request.post('/api/login', { data: { username, password: PASSWORD } })).status()).toBe(403);
  });

  test('allows self-deletion and makes deletion of an absent user idempotent', async ({ admin, playwright, server }) => {
    const username = 'users-self-delete';
    await create(admin, username, true);
    const self = await signIn(playwright, server, { username, password: PASSWORD });
    for (const api of [self, admin]) {
      const response = await api.delete(`/api/admin/user/delete/${username}`);
      expect(response.status()).toBe(200);
      expect(await response.json()).toEqual({ success: true });
    }
    expect(await list(admin)).not.toContainEqual({ username, is_admin: true });
  });

  test('renames a user without changing its role or password', async ({ admin, playwright, server }) => {
    const [original, renamed] = ['users-rename-source', 'users-rename-target'];
    await create(admin, original);
    const response = await admin.post(`/admin/user/edit/${original}`, { form: { username: renamed } });
    expect(response.status()).toBe(303);
    const users = await list(admin);
    expect(users).toContainEqual({ username: renamed, is_admin: false });
    expect(users).not.toContainEqual({ username: original, is_admin: false });
    const login = await signIn(playwright, server, { username: renamed, password: PASSWORD });
    expect((await login.get('/api/admin/users')).status()).toBe(403);
  });

  test('rejects invalid credentials at creation and accepts the minimum valid boundaries', async ({ admin, playwright, server }) => {
    const before = await list(admin);
    for (const [username, password] of [
      ['ab', 'valid1'],
      ['1users-invalid', 'valid1'],
      ['users-invalid!', 'valid1'],
      ['éusers-invalid', 'valid1'],
      ['users-short-password', '12345'],
      ['users-nonascii-password', 'abcdeé'],
    ]) {
      const response = await admin.post('/api/admin/users', { data: { username, password, is_admin: false } });
      expect(response.status(), username).toBe(400);
    }
    expect(await list(admin)).toEqual(before);
    const boundary = { username: 'A_1', password: '123456' };
    expect((await admin.post('/api/admin/users', { data: { ...boundary, is_admin: false } })).status()).toBe(201);
    await signIn(playwright, server, boundary);
  });

  test('rejects browser creation and renaming without changing the existing user', async ({ admin, playwright, server }) => {
    const username = 'users-validation-source';
    await create(admin, username);
    const before = await list(admin);
    for (const [path, name] of [['/admin/user/edit', 'ab'], [`/admin/user/edit/${username}`, 'invalid!']]) {
      const response = await admin.post(path, { form: { username: name, password: PASSWORD } });
      expect(response.status()).toBe(303);
      const target = new URL(response.headers()['location'], server.url);
      expect(target.pathname).toBe('/admin/user/edit');
      expect(target.searchParams.has('error')).toBe(true);
      expect((await admin.get(target.href)).status()).toBe(200);
    }
    expect(await list(admin)).toEqual(before);
    await signIn(playwright, server, { username, password: PASSWORD });
  });

  test('keeps the old password on empty or invalid password updates', async ({ admin, playwright, server }) => {
    const username = 'users-password-source';
    await create(admin, username);
    for (const [password, status] of [['', 204], ['abcdeé', 400]] as const) {
      const response = await admin.patch(`/api/admin/users/${username}`, { data: { is_admin: false, password } });
      expect(response.status()).toBe(status);
      await signIn(playwright, server, { username, password: PASSWORD });
    }
    const login = await signIn(playwright, server, { username, password: PASSWORD });
    const change = await login.post('/api/user/change-password', { data: { current_password: PASSWORD, new_password: 'abcdeé' } });
    expect(change.status()).toBe(400);
    await signIn(playwright, server, { username, password: PASSWORD });
  });
});
