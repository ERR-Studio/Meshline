// SPDX-License-Identifier: GPL-3.0-or-later
//! 展示文案。中文面向用户，标识符保持英文。

import type { ConversationKind, MessageState, Role } from '../api/types';

/** 会话类型的中文名。三种，没有第四种（C-CONV-1）。 */
export const CONVERSATION_KIND_LABEL: Record<ConversationKind, string> = {
  direct: '私聊',
  group: '群组',
  channel: 'Channel',
};

/** 状态的显示顺序：本地待上链 → 已上链待投递 → 已投递（规格「消息状态机」）。 */
export const MESSAGE_STATE_ORDER: readonly MessageState[] = [
  'localPendingChain',
  'onChainPendingDelivery',
  'delivered',
];

/** 状态的中文名，逐个点明它代表什么。 */
export const MESSAGE_STATE_LABEL: Record<MessageState, string> = {
  localPendingChain: '本地待上链',
  onChainPendingDelivery: '已上链待投递',
  delivered: '已投递',
};

/** 状态的补充说明。「已投递」不等于已读，文案里必须说清楚（C-MSG-5）。 */
export const MESSAGE_STATE_HINT: Record<MessageState, string> = {
  localPendingChain: '只在本机存在，尚未写入账本',
  onChainPendingDelivery: '已写入账本，正在经 P2P 或 relay 传输',
  delivered: '已到达接收方设备，不代表已读',
};

/** 角色中文名。 */
export const ROLE_LABEL: Record<Role, string> = {
  client: '客户端',
  relay: '转发',
  storage: '存储',
  bootstrap: 'bootstrap 引导',
};

/** 角色的职责说明。 */
export const ROLE_HINT: Record<Role, string> = {
  client: '收发消息、存取文件、维护本地状态。普通用户设备的默认职责',
  relay: '为他人中继报文。可选路径，不因承担它而成为必经枢纽',
  storage: '为他人存放密文分片。不因此获得明文或身份注册权限',
  bootstrap: '只用于节点发现引导，不获得明文或结算特权',
};

/** 角色列表的显示文案。空列表不是合法状态：客户端职责始终存在（C-ROLE-4）。 */
export function roleSummary(roles: readonly Role[]): string {
  if (roles.length === 0) {
    return '未配置任何角色';
  }
  return roles.map((role) => ROLE_LABEL[role]).join(' · ');
}

/** 时间格式：本地时区的时分，配合日期使用。 */
export function formatClock(ms: number): string {
  return new Date(ms).toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' });
}

/** 日期格式：本地时区的年月日。 */
export function formatDay(ms: number): string {
  return new Date(ms).toLocaleDateString('zh-CN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  });
}
