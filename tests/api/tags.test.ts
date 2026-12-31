import { expect, test } from '../fixtures';
import { titleByName } from '../helpers/catalog';

test.describe('Title tags API', () => {
  test('returns the Mango JSON error for a missing title', async ({ reader }) => {
    const response = await reader.get('/api/tags/nonexistent-title');
    expect(response.status()).toBe(200);
    expect(await response.json()).toEqual({ success: false, error: 'Nil assertion failed' });
  });

  test('adds and deletes exactly the requested tag with Mango success bodies', async ({ admin }) => {
    const { id } = await titleByName(admin, 'Test Manga Foxtrot');
    const tags = async () => {
      const response = await admin.get(`/api/tags/${id}`);
      expect(response.status()).toBe(200);
      return response.json();
    };
    expect(await tags()).toEqual({ success: true, tags: [] });
    for (const tag of ['first', 'second & third']) {
      const added = await admin.put(`/api/admin/tags/${id}/${encodeURIComponent(tag)}`);
      expect(added.status()).toBe(200);
      expect(await added.json()).toEqual({ success: true, error: null });
    }
    expect((await tags()).tags.sort()).toEqual(['first', 'second & third']);
    const { tags: byTag } = await (await admin.get('/api/tag_titles')).json();
    expect(byTag).toMatchObject({ first: [id], 'second & third': [id] });
    for (const [tag, left] of [['first', ['second & third']], ['second & third', []]] as const) {
      const deleted = await admin.delete(`/api/admin/tags/${id}/${encodeURIComponent(tag)}`);
      expect(deleted.status()).toBe(200);
      expect(await deleted.json()).toEqual({ success: true, error: null });
      expect((await tags()).tags).toEqual(left);
    }
  });
});
