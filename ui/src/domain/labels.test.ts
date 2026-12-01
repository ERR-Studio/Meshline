// SPDX-License-Identifier: GPL-3.0-or-later
import { describe, expect, it } from 'vitest';

import type { ConversationKind, MessageState, Role } from '../api/types';
import {
  CONVERSATION_KIND_LABEL,
  MESSAGE_STATE_HINT,
  MESSAGE_STATE_LABEL,
  MESSAGE_STATE_ORDER,
  ROLE_HINT,
  ROLE_LABEL,
  formatClock,
  roleSummary,
} from './labels';

describe('消息状态', () => {
  it('恰好三个状态，顺序为本地待上链 → 已上链待投递 → 已投递', () => {
    expect(MESSAGE_STATE_ORDER).toEqual([
      'localPendingChain',
      'onChainPendingDelivery',
      'delivered',
    ]);
  });

  it('没有已读状态，文案里也不出现已读回执', () => {
    const states: readonly MessageState[] = MESSAGE_STATE_ORDER;
    const texts = states.flatMap((state) => [MESSAGE_STATE_LABEL[state], MESSAGE_STATE_HINT[state]]);
    expect(texts.some((text) => text.includes('已读回执'))).toBe(false);
    expect(MESSAGE_STATE_HINT.delivered).toContain('不代表已读');
  });
});

describe('标签', () => {
  it('会话类型恰好三种', () => {
    const kinds: readonly ConversationKind[] = ['direct', 'group', 'channel'];
    expect(Object.keys(CONVERSATION_KIND_LABEL).sort()).toEqual([...kinds].sort());
  });

  it('角色四种，都有中文名与职责说明', () => {
    const roles: readonly Role[] = ['client', 'relay', 'storage', 'bootstrap'];
    for (const role of roles) {
      expect(ROLE_LABEL[role].length).toBeGreaterThan(0);
      expect(ROLE_HINT[role].length).toBeGreaterThan(0);
    }
  });

  it('角色摘要按给定顺序拼接，空角色列表如实说明', () => {
    expect(roleSummary(['client', 'relay'])).toBe('客户端 · 转发');
    expect(roleSummary([])).toBe('未配置任何角色');
  });

  it('时间格式化不抛错且包含冒号', () => {
    expect(formatClock(1_765_000_000_000)).toContain(':');
  });
});
