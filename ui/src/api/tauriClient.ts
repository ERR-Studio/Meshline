//! Tauri 外壳的 ClientApi 实现：这里是唯一一处「UI 如何拿到数据」的传输代码。
//!
//! 它自己不产生任何数据，也不伪造成功：每个方法把结果转给外壳里的 Rust `ClientApi`，
//! 失败原样抛成 [`ClientApiFailureError`]。Rust 侧的替身实现是 `StandInClientApi`。

import { invoke } from '@tauri-apps/api/core';

import type { ClientApi } from './client';
import { ClientApiFailureError, normalizeFailure } from './errors';
import type {
  CoinBalance,
  Contact,
  ContactExchange,
  Conversation,
  Message,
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
    messages: (conversationId) => call<Message[]>('messages', 'messages', { conversationId }),
    sendMessage: (conversationId, body) =>
      call<Message>('sendMessage', 'send_message', { conversationId, body }),
    addContact: (exchange: ContactExchange) =>
      call<Contact>('addContact', 'add_contact', {
        mode: exchange.mode,
        value: exchange.value,
      }),
    coinBalance: () => call<CoinBalance>('coinBalance', 'coin_balance'),
  };
}
