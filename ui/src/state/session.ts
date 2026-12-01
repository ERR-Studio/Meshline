//! 会话状态。整个 UI 只有一个 ClientApi 实例，在 `main.ts` 里装配，这里只持有引用。

import { reactive } from 'vue';

import type { ClientApi } from '../api/client';
import { failureOf } from '../api/errors';
import type {
  ClientApiFailure,
  CoinBalance,
  Contact,
  ContactExchange,
  Conversation,
  Message,
  Startup,
} from '../api/types';

/** 侧栏可切换的区块。`chat` 的具体视图由选中会话的类型决定。 */
export type Screen = 'conversations' | 'chat' | 'contacts' | 'settings';

export interface SessionState {
  startup: Startup | null;
  startupFailure: ClientApiFailure | null;
  conversations: readonly Conversation[];
  conversationsFailure: ClientApiFailure | null;
  selectedId: string | null;
  messages: readonly Message[];
  messagesFailure: ClientApiFailure | null;
  sendFailure: ClientApiFailure | null;
  balance: CoinBalance | null;
  balanceFailure: ClientApiFailure | null;
  screen: Screen;
}

/** 单例状态。字段全部来自 ClientApi，界面不自造数据。 */
export const session = reactive<SessionState>({
  startup: null,
  startupFailure: null,
  conversations: [],
  conversationsFailure: null,
  selectedId: null,
  messages: [],
  messagesFailure: null,
  sendFailure: null,
  balance: null,
  balanceFailure: null,
  screen: 'conversations',
});

let client: ClientApi | null = null;

/** 每次打开会话自增。晚到的响应只有在代次仍然是最新时才允许写进当前会话。 */
let transcriptGeneration = 0;

/** 装配唯一的 ClientApi。App 只会在 Tauri 外壳里挂载，未装配属于编程错误。 */
export function attach(api: ClientApi): void {
  client = api;
}

function api(operation: string): ClientApi {
  if (client === null) {
    throw new Error(`${operation}: ClientApi 未装配`);
  }
  return client;
}

/** 读角色与能力，再列会话。启动失败时界面只显示失败原因，不显示任何编造的角色。 */
export async function boot(): Promise<void> {
  try {
    session.startup = await api('startup').startup();
  } catch (cause) {
    session.startupFailure = failureOf('startup', cause);
    return;
  }
  await refreshConversations();
}

/** 重新拉会话列表。空列表是合法结果，界面据此显示空状态。 */
export async function refreshConversations(): Promise<void> {
  try {
    session.conversations = await api('conversations').conversations();
    session.conversationsFailure = null;
  } catch (cause) {
    session.conversationsFailure = failureOf('conversations', cause);
  }
}

/** 打开一个会话并取它的消息。在 A 的响应回来之前切到 B 时，A 的响应会被丢弃。 */
export async function openConversation(id: string): Promise<void> {
  const generation = ++transcriptGeneration;
  session.selectedId = id;
  session.screen = 'chat';
  session.messages = [];
  session.messagesFailure = null;
  session.sendFailure = null;
  try {
    const messages = await api('messages').messages(id);
    if (generation !== transcriptGeneration) {
      return;
    }
    session.messages = messages.filter((message) => message.conversationId === id);
  } catch (cause) {
    if (generation !== transcriptGeneration) {
      return;
    }
    session.messagesFailure = failureOf('messages', cause);
  }
}

/**
 * 发送。返回是否真的送到了节点：只有 true，输入框才清空草稿。
 *
 * 真实节点接线之前这里必然失败，失败原样显示，草稿保留在输入框里。
 */
export async function sendMessage(body: string): Promise<boolean> {
  const conversationId = session.selectedId;
  if (conversationId === null) {
    return false;
  }
  const generation = transcriptGeneration;
  session.sendFailure = null;
  try {
    const message = await api('sendMessage').sendMessage(conversationId, body);
    if (generation === transcriptGeneration) {
      session.messages = [...session.messages, message];
    }
    return true;
  } catch (cause) {
    if (generation === transcriptGeneration) {
      session.sendFailure = failureOf('sendMessage', cause);
    }
    return false;
  }
}

/** 保存一次换来的公钥。真实节点接线之前必然失败。 */
export async function addContact(exchange: ContactExchange): Promise<Contact | ClientApiFailure> {
  try {
    return await api('addContact').addContact(exchange);
  } catch (cause) {
    return failureOf('addContact', cause);
  }
}

/** 读 Coin 余额。失败时界面显示失败原因，不显示数字。 */
export async function loadBalance(): Promise<void> {
  session.balanceFailure = null;
  try {
    session.balance = await api('coinBalance').coinBalance();
  } catch (cause) {
    session.balanceFailure = failureOf('coinBalance', cause);
  }
}

/** 当前选中的会话。 */
export function selectedConversation(): Conversation | null {
  return session.conversations.find((item) => item.id === session.selectedId) ?? null;
}

/** 切换侧栏区块。 */
export function navigate(screen: Screen): void {
  session.screen = screen;
}
