// SPDX-License-Identifier: GPL-3.0-or-later
import { describe, expect, it } from 'vitest';

import type { Conversation, SelfRole } from '../api/types';
import { composerGrant } from './capability';

function conversation(kind: Conversation['kind'], selfRole: SelfRole): Conversation {
  return {
    id: `${kind}-${selfRole}`,
    kind,
    title: 't',
    subtitle: 's',
    selfRole,
    lastMessageAtMs: null,
    locked: false,
  };
}

describe('composerGrant', () => {
  it('给私聊与群组的成员与所有者发出发送凭据', () => {
    for (const kind of ['direct', 'group'] as const) {
      for (const selfRole of ['owner', 'member'] as const) {
        expect(composerGrant(conversation(kind, selfRole))).toEqual({ kind });
      }
    }
  });

  it('对 channel 一律返回 null：订阅者与所有者都拿不到回复入口', () => {
    for (const selfRole of ['owner', 'member', 'subscriber'] as const) {
      expect(composerGrant(conversation('channel', selfRole))).toBeNull();
    }
  });

  it('不在会话里的一方也拿不到凭据', () => {
    expect(composerGrant(conversation('direct', 'subscriber'))).toBeNull();
    expect(composerGrant(conversation('group', 'subscriber'))).toBeNull();
  });
});
