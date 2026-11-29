import { describe, expect, it } from 'vitest';
import type { Me } from './hub';
import { canOnPost } from './permissions';

const tiktokEditor: Me = {
  id: 'me',
  email: 'rita@fanout.test',
  name: 'Rita',
  permissions: [],
  channel_permissions: { tt: ['post.view', 'post.create', 'post.edit.own', 'post.submit', 'post.delete'] },
};
const own = { created_by: { id: 'me', name: 'Rita', email: 'rita@fanout.test' } };
const foreign = { created_by: { id: 'other', name: 'Erik', email: 'erik@fanout.test' } };

describe('canOnPost', () => {
  it('lets a channel-scoped author work on her own channel-less draft', () => {
    expect(canOnPost(tiktokEditor, 'post.edit.own', own, [])).toBe(true);
    expect(canOnPost(tiktokEditor, 'post.submit', own, [])).toBe(true);
  });

  it('keeps delete and someone else’s channel-less draft global-only', () => {
    expect(canOnPost(tiktokEditor, 'post.delete', own, [])).toBe(false);
    expect(canOnPost(tiktokEditor, 'post.submit', foreign, [])).toBe(false);
  });

  it('checks every channel of a post with channels', () => {
    expect(canOnPost(tiktokEditor, 'post.delete', foreign, ['tt'])).toBe(true);
    expect(canOnPost(tiktokEditor, 'post.delete', foreign, ['tt', 'yt'])).toBe(false);
  });
});
