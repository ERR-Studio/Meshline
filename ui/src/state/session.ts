// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话状态。整个 UI 只有一个 ClientApi 实例，在 `main.ts` 里装配，这里只持有引用。

import { reactive } from 'vue';

import type { ClientApi } from '../api/client';
import { failureOf, required } from '../api/errors';
import type {
  ClientApiFailure,
  CoinBalance,
  Contact,
  ContactExchange,
  Conversation,
  ConversationDetail,
  Message,
  MessageGapEvent,
  MessageStateEvent,
  MessagePage,
  MessageState,
  Startup,
} from '../api/types';
import { lockOf, unlockWith, vault } from './vault';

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
  /** 每个会话各自的管理失败原因（改群名、增删成员）。失败跟着会话走。 */
  manageFailures: Record<string, ClientApiFailure | undefined>;
  /** 当前会话的详情：成员、所有者与本端的位置。 */
  detail: ConversationDetail | null;
  detailFailure: ClientApiFailure | null;
  /** 下一页历史的游标；null 表示没有更多。 */
  nextCursor: number | null;
  /** 最近一次新建会话的失败原因。 */
  createFailure: ClientApiFailure | null;
  /** 是否正在取下一页。 */
  loadingMore: boolean;
  moreFailure: ClientApiFailure | null;
  balance: CoinBalance | null;
  balanceFailure: ClientApiFailure | null;
  /** 读不到联系人卡片时的原因；卡片为空与读失败是两件事。 */
  contactCardFailure: ClientApiFailure | null;
  /** 推送被丢掉的条数；非 null 表示本端记录可能不完整。 */
  gap: number | null;
  /** 本端的联系人卡片（线下交换的那段文本）。 */
  contactCard: string | null;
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
  manageFailures: {},
  detail: null,
  detailFailure: null,
  nextCursor: null,
  createFailure: null,
  loadingMore: false,
  moreFailure: null,
  balance: null,
  balanceFailure: null,
  contactCardFailure: null,
  gap: null,
  contactCard: null,
  screen: 'conversations',
});

let client: ClientApi | null = null;

/** 每次打开会话自增。晚到的响应只有在代次仍然是最新时才允许写进当前会话。 */
let transcriptGeneration = 0;

/**
 * 推送来的状态推进按消息编号留着。
 *
 * 状态可能**早于**消息本身到达：快速的对端在 `sendMessage` 的返回值回到界面之前就确认了投递。
 * 直接丢掉那条更新会让徽标永远停在「已上链待投递」，所以先记下，消息进列表时补上。
 */
const pendingStates = new Map<string, MessageState>();

function withState(message: Message): Message {
  const state = pendingStates.get(message.id);
  if (state === undefined || state === message.state) {
    return message;
  }
  pendingStates.delete(message.id);
  return { ...message, state };
}

/**
 * 按编号去重，再按历史序号排序。
 *
 * 排序键只有一个：节点写进日志的序号。翻页取回的旧消息、推送到达的新消息、本端刚发出的消息都带
 * 它，所以「谁先到列表里」不影响顺序——只按到达顺序拼接的话，先推到的一页会把列表打乱。
 * 没有序号的（还没落盘的那一条）排在最后，也就是「最新」。
 */
function order(messages: readonly Message[]): Message[] {
  const byId = new Map<string, Message>();
  for (const message of messages) {
    if (!byId.has(message.id)) {
      byId.set(message.id, message);
    }
  }
  const seqOf = (message: Message): number =>
    message.seq === null ? Number.MAX_SAFE_INTEGER : message.seq;
  return [...byId.values()].sort((left, right) => seqOf(left) - seqOf(right));
}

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
  // 状态库锁着时节点起不来，但这不是一条「节点坏了」：界面要问一次口令，然后把该看的接着看完。
  const lock = lockOf(session.startup);
  vault.lock = lock;
  if (lock !== null) {
    return;
  }
  await refreshConversations();
}

/**
 * 交一句口令去解锁，成功之后接着做启动那一步：角色、会话列表，以及刚才打开着的那个会话。
 *
 * 口令只以参数形式经过这里，不落进 `session`。解锁本身失败时返回那条失败（界面据此重问，或者
 * 在文件变了的时候停止重问），不改动任何已经显示出来的数据。
 */
export async function unlockVault(passphrase: string): Promise<ClientApiFailure | null> {
  const failure = await unlockWith(api('unlock'), passphrase);
  if (failure !== null) {
    return failure;
  }
  // 解锁之后节点才起得来：把启动时被挡下的那些读补上，而不是让用户自己去点一遍。
  await boot();
  if (session.selectedId !== null) {
    await openConversation(session.selectedId);
  }
  return null;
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

/**
 * 打开一个会话：取第一页历史与它的详情。在 A 的响应回来之前切到 B 时，A 的响应会被丢弃。
 *
 * 历史来自节点的盘上（`data_dir/history/`），所以重启之后打开同一个会话仍然看得到以前的消息。
 */
export async function openConversation(id: string): Promise<void> {
  const generation = ++transcriptGeneration;
  session.selectedId = id;
  session.screen = 'chat';
  session.messages = [];
  session.messagesFailure = null;
  session.nextCursor = null;
  session.moreFailure = null;
  session.detail = null;
  session.detailFailure = null;
  await Promise.all([loadFirstPage(id, generation), loadDetail(id, generation)]);
}

/** 一页历史。有游标接口就用游标，没有就退回第一页（旧后端只有这一条读路径）。 */
async function fetchPage(id: string, after: number | null): Promise<MessagePage> {
  const client = api('messages');
  if (client.messagesPage !== undefined) {
    return client.messagesPage(id, after);
  }
  const messages = await client.messages(id);
  return { messages, next: null };
}

async function loadFirstPage(id: string, generation: number): Promise<void> {
  try {
    const page = await fetchPage(id, null);
    if (generation !== transcriptGeneration) {
      return;
    }
    // 快照回来之前推过来的消息不能被这一行覆盖掉：合并、按编号去重、按序号排。
    const snapshot = page.messages.filter((message) => message.conversationId === id);
    session.messages = order([...snapshot, ...session.messages].map(withState));
    session.nextCursor = page.next;
  } catch (cause) {
    if (generation !== transcriptGeneration) {
      return;
    }
    session.messagesFailure = failureOf('messages', cause);
  }
}

/**
 * 取下一页（更晚的）历史，接在列表末尾。
 *
 * 游标是节点的日志序号：页与页之间不会重复，也不会跳过已经写进日志的消息。
 */
export async function loadMore(): Promise<void> {
  const id = session.selectedId;
  if (id === null || session.nextCursor === null || session.loadingMore) {
    return;
  }
  const generation = transcriptGeneration;
  session.loadingMore = true;
  session.moreFailure = null;
  try {
    const page = await fetchPage(id, session.nextCursor);
    if (generation !== transcriptGeneration || session.selectedId !== id) {
      return;
    }
    const next = page.messages.filter((message) => message.conversationId === id);
    // 请求在途时推到列表里的消息比这一页还晚：按序号排，它们自然落到页后面。
    session.messages = order([...session.messages, ...next].map(withState));
    session.nextCursor = page.next;
  } catch (cause) {
    session.moreFailure = failureOf('messages', cause);
  } finally {
    session.loadingMore = false;
  }
}

/** 会话详情（成员、所有者）。后端没有这条接口时保持 `null`，界面显示失败原因而不是编成员。 */
async function loadDetail(id: string, generation: number): Promise<void> {
  const current = api('conversation');
  if (current.conversation === undefined) {
    return;
  }
  try {
    const detail = await current.conversation(id);
    if (generation !== transcriptGeneration || session.selectedId !== id) {
      return;
    }
    session.detail = detail;
  } catch (cause) {
    if (generation !== transcriptGeneration) {
      return;
    }
    session.detailFailure = failureOf('conversation', cause);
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
      session.messages = order([...session.messages, message].map(withState));
    }
    return true;
  } catch (cause) {
    session.sendFailures[conversationId] = failureOf('sendMessage', cause);
    return false;
  } finally {
    delete session.sending[conversationId];
  }
}

/**
 * 在 Channel 上以所有者身份发布。失败时原样记在会话名下，界面显示节点给的原因。
 *
 * 订阅者没有这条路径：界面上那个输入框只在 `selfRole === 'owner'` 时才存在。
 */
export async function publishMessage(conversationId: string, body: string): Promise<boolean> {
  if (session.sending[conversationId] === true) {
    return false;
  }
  const generation = transcriptGeneration;
  session.sending[conversationId] = true;
  delete session.sendFailures[conversationId];
  try {
    const client = api('publish');
    const message = await required(client.publish, 'publish').call(client, conversationId, body);
    if ((session.drafts[conversationId] ?? '').trim() === body.trim()) {
      delete session.drafts[conversationId];
    }
    if (generation === transcriptGeneration && session.selectedId === conversationId) {
      session.messages = order([...session.messages, message].map(withState));
    }
    return true;
  } catch (cause) {
    session.sendFailures[conversationId] = failureOf('publish', cause);
    return false;
  } finally {
    delete session.sending[conversationId];
  }
}

/** 建一个群：返回新会话的标识，失败返回 `null` 并把原因记在 `createFailure` 上。 */
export async function createGroup(name: string, members: readonly string[]): Promise<string | null> {
  return create('createGroup', (client) =>
    required(client.createGroup, 'createGroup').call(client, name, members),
  );
}

/** 建一个 Channel：返回新会话的标识，失败返回 `null`。 */
export async function createChannel(name: string, subscribers: readonly string[]): Promise<string | null> {
  return create('createChannel', (client) =>
    required(client.createChannel, 'createChannel').call(client, name, subscribers),
  );
}

async function create(
  operation: string,
  work: (client: ClientApi) => Promise<ConversationDetail>,
): Promise<string | null> {
  session.createFailure = null;
  try {
    const detail = await work(api(operation));
    await refreshConversations();
    return detail.id;
  } catch (cause) {
    session.createFailure = failureOf(operation, cause);
    return null;
  }
}

/** 管理动作：改群名、增删成员。授权在节点里做，失败原样交给界面。 */
export async function manageGroup(
  conversationId: string,
  work: (api: ClientApi) => Promise<unknown>,
): Promise<boolean> {
  delete session.manageFailures[conversationId];
  try {
    await work(api('manageGroup'));
  } catch (cause) {
    session.manageFailures[conversationId] = failureOf('manageGroup', cause);
    return false;
  }
  await refreshConversations();
  await loadDetail(session.selectedId ?? conversationId, transcriptGeneration);
  return true;
}

/** 改群名。只有群主的记录会被接受。 */
export async function renameGroup(conversationId: string, name: string): Promise<boolean> {
  return manageGroup(conversationId, (client) =>
    required(client.renameGroup, 'renameGroup').call(client, conversationId, name),
  );
}

/** 把一个身份加进群。 */
export async function addGroupMember(conversationId: string, memberId: string): Promise<boolean> {
  return manageGroup(conversationId, (client) =>
    required(client.addGroupMember, 'addGroupMember').call(client, conversationId, memberId),
  );
}

/** 把一个身份移出群。 */
export async function removeGroupMember(conversationId: string, memberId: string): Promise<boolean> {
  return manageGroup(conversationId, (client) =>
    required(client.removeGroupMember, 'removeGroupMember').call(client, conversationId, memberId),
  );
}

/** 本端在这个会话里是不是群主/频道所有者：管理控件只在是的时候出现在组件树里。 */
export function isOwner(conversation: Conversation): boolean {
  return conversation.selfRole === 'owner';
}

/** 读本端的联系人卡片。失败时只记在卡片名下，不影响别的路径。 */
export async function loadContactCard(): Promise<void> {
  try {
    session.contactCard = await api('contactCard').contactCard();
  } catch (cause) {
    session.contactCard = null;
    session.contactCardFailure = failureOf('contactCard', cause);
  }
}

/** 保存一次换来的公钥。 */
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
  if (session.selectedId === message.conversationId) {
    session.messages = order([...session.messages, message].map(withState));
  }
  const current = session.conversations.find((item) => item.id === message.conversationId);
  if (current !== undefined) {
    const updated: Conversation = { ...current, lastMessageAtMs: message.sentAtMs };
    session.conversations = [updated, ...session.conversations.filter((item) => item.id !== current.id)];
  }
}

/** 一条状态推进落进记录。界面上的徽标因此换成新状态，不需要重新打开会话。 */
export function applyState(event: MessageStateEvent): void {
  pendingStates.set(event.messageId, event.state);
  if (session.selectedId !== event.conversationId) {
    return;
  }
  session.messages = session.messages.map((message) =>
    message.id === event.messageId ? { ...message, state: event.state } : message,
  );
}

/** 推送在链路拥塞时被丢掉了：记下条数，界面说明本端记录可能不完整，不假装没发生。 */
export function applyGap(event: MessageGapEvent): void {
  session.gap = (session.gap ?? 0) + event.dropped;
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
  if (api.onMessageGap !== undefined) {
    await api.onMessageGap(applyGap);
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
