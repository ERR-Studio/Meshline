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
  MessageStateEvent,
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
  /** 每个会话各自的发送失败原因。失败跟着会话走，不跟着当前选择走。 */
  sendFailures: Record<string, ClientApiFailure | undefined>;
  /** 每个会话各自的草稿。切走再切回来时草稿还在，发送失败时也不会被吃掉。 */
  drafts: Record<string, string | undefined>;
  /** 每个会话是否有一条正在发送的消息。放在 store 而不是组件里：切走再切回来不能绕开它。 */
  sending: Record<string, boolean | undefined>;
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
  sendFailures: {},
  drafts: {},
  sending: {},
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
 * 发送。返回是否真的送到了节点；成功时由这里清掉该会话的草稿。
 *
 * 失败记在**这个会话**名下，不是「当前选中会话」名下：发完就切走的用户回头打开 A，仍能看到
 * 刚才那条为什么没发出去，草稿也还在。真实节点接线之前这里必然失败，失败原样显示。
 */
export async function sendMessage(conversationId: string, body: string): Promise<boolean> {
  if (session.sending[conversationId] === true) {
    return false;
  }
  const generation = transcriptGeneration;
  session.sending[conversationId] = true;
  delete session.sendFailures[conversationId];
  try {
    const message = await api('sendMessage').sendMessage(conversationId, body);
    // 只清掉刚发出去的那一段：发送在途时用户可能已经接着写了新的内容。
    if ((session.drafts[conversationId] ?? '').trim() === body.trim()) {
      delete session.drafts[conversationId];
    }
    if (generation === transcriptGeneration && session.selectedId === conversationId) {
      session.messages = [...session.messages, message];
    }
    return true;
  } catch (cause) {
    session.sendFailures[conversationId] = failureOf('sendMessage', cause);
    return false;
  } finally {
    delete session.sending[conversationId];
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

/**
 * 一条节点推过来的消息落进记录：会话窗口开着时它直接出现在对话里，不需要刷新，也不是轮询来的。
 *
 * 同一条消息重复推来（传输层重发）按编号去重，界面不会出现两份。
 */
export function applyIncoming(message: Message): void {
  if (session.selectedId === message.conversationId && !session.messages.some((existing) => existing.id === message.id)) {
    session.messages = [...session.messages, message];
  }
  const current = session.conversations.find((item) => item.id === message.conversationId);
  if (current !== undefined) {
    const updated: Conversation = { ...current, lastMessageAtMs: message.sentAtMs };
    session.conversations = [updated, ...session.conversations.filter((item) => item.id !== current.id)];
  }
}

/** 一条状态推进落进记录。界面上的徽标因此换成新状态，不需要重新打开会话。 */
export function applyState(event: MessageStateEvent): void {
  if (session.selectedId !== event.conversationId) {
    return;
  }
  session.messages = session.messages.map((message) =>
    message.id === event.messageId ? { ...message, state: event.state } : message,
  );
}

/** 接上节点的事件流。外壳没有这条通道时不报错：界面照样能读，只是收不到主动推送。 */
export async function subscribeIncoming(): Promise<void> {
  const api = client;
  if (api === null) {
    return;
  }
  if (api.onIncomingMessage !== undefined) {
    await api.onIncomingMessage(applyIncoming);
  }
  if (api.onMessageState !== undefined) {
    await api.onMessageState(applyState);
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
