// SPDX-License-Identifier: GPL-3.0-or-later
//! Tauri 外壳的 ClientApi 实现：这里是唯一一处「UI 如何拿到数据」的传输代码。
//!
//! 它自己不产生任何数据，也不伪造成功：每个方法把结果转给外壳里的 Rust `ClientApi`，
//! 失败原样抛成 [`ClientApiFailureError`]。Rust 侧的实现是 `NodeClientApi`（真节点）。
//! 收到的消息由外壳 emit `meshline://message` 事件推来，这里只负责把它接上，不轮询。

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import type { ClientApi } from './client';
import { ClientApiFailureError, normalizeFailure } from './errors';
import type {
  CoinBalance,
  Contact,
  ContactExchange,
  Conversation,
  ConversationDetail,
  Message,
  MessageGapEvent,
  MessagePage,
  MessageStateEvent,
  Startup,
} from './types';

async function call<T>(operation: string, command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (cause) {
    throw new ClientApiFailureError(normalizeFailure(operation, cause));
  }
}

/** 唯一的外壳实现。真实节点接线后，替换的是 Rust 侧实现，这里不动。 */
export function createTauriClient(): ClientApi {
  return {
    startup: () => call<Startup>('startup', 'startup'),
    conversations: () => call<Conversation[]>('conversations', 'conversations'),
    unlock: (passphrase) => call<void>('unlock', 'unlock', { passphrase }),
    messages: (conversationId) => call<Message[]>('messages', 'messages', { conversationId }),
    sendMessage: (conversationId, body) =>
      call<Message>('sendMessage', 'send_message', { conversationId, body }),
    messagesPage: (conversationId, after) =>
      call<MessagePage>('messagesPage', 'messages_page', { conversationId, after: after ?? null }),
    conversation: (conversationId) =>
      call<ConversationDetail>('conversation', 'conversation', { conversationId }),
    publish: (conversationId, body) =>
      call<Message>('publish', 'publish_message', { conversationId, body }),
    createGroup: (name, members) =>
      call<ConversationDetail>('createGroup', 'create_group', { name, members }),
    renameGroup: (conversationId, name) =>
      call<ConversationDetail>('renameGroup', 'rename_group', { conversationId, name }),
    addGroupMember: (conversationId, memberId) =>
      call<ConversationDetail>('addGroupMember', 'add_group_member', { conversationId, member: memberId }),
    removeGroupMember: (conversationId, memberId) =>
      call<ConversationDetail>('removeGroupMember', 'remove_group_member', {
        conversationId,
        member: memberId,
      }),
    createChannel: (name, subscribers) =>
      call<ConversationDetail>('createChannel', 'create_channel', { name, subscribers }),
    subscribeChannel: (owner, channel) =>
      call<void>('subscribeChannel', 'subscribe_channel', { owner, channel }),
    addContact: (exchange: ContactExchange) =>
      call<Contact>('addContact', 'add_contact', {
        mode: exchange.mode,
        value: exchange.value,
      }),
    contactCard: () => call<string>('contactCard', 'contact_card'),
    coinBalance: () => call<CoinBalance>('coinBalance', 'coin_balance'),
    onIncomingMessage: async (handler) =>
      listen<Message>('meshline://message', (event) => handler(event.payload)),
    onMessageState: async (handler) =>
      listen<MessageStateEvent>('meshline://message-state', (event) => handler(event.payload)),
    onMessageGap: async (handler) =>
      listen<MessageGapEvent>('meshline://message-gap', (event) => handler(event.payload)),
  };
}
