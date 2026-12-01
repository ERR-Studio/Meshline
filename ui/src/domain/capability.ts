// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话能力判断。发布权限是三种会话唯一的差异（C-CONV-3），所以集中在这里判断一次。

import type { Conversation } from '../api/types';

/**
 * 发送能力凭据。
 *
 * `Composer.vue` 的 props 只接受这个类型，而它只能由 [`composerGrant`] 产出；Channel 永远
 * 拿不到凭据，因此「Channel 里没有输入框」不是 CSS 隐藏，而是组件树里根本组不出来（C-CONV-3）。
 */
export interface ComposerGrant {
  readonly kind: 'direct' | 'group';
}

/** 给定会话，本端能否发言。Channel 一律返回 null：订阅者和所有者都没有回复入口。 */
export function composerGrant(conversation: Conversation): ComposerGrant | null {
  switch (conversation.kind) {
    case 'channel':
      return null;
    case 'direct':
    case 'group':
      return conversation.selfRole === 'subscriber' ? null : { kind: conversation.kind };
  }
}
