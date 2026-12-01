// SPDX-License-Identifier: GPL-3.0-or-later
// 会话状态的并发、失败路径与推送。这里的 TestClient 只是测试替身，用于控制响应时机；
// 产品里唯一的实现仍然在 Rust 侧（NodeClientApi，背后是一个真的 meshline-node）。

import { beforeEach, describe, expect, it } from 'vitest';

import type { ClientApi } from '../api/client';
import { ClientApiFailureError } from '../api/errors';
import type { CoinBalance, Contact, Message, MessagePage, Startup } from '../api/types';
import {
  applyGap,
  applyIncoming,
  applyState,
  attach,
  loadMore,
  openConversation,
  sendMessage,
  session,
} from './session';

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function message(id: string, conversationId: string, seq = 1): Message {
  return {
    id,
    conversationId,
    senderLabel: 'x',
    sentAtMs: seq,
    state: 'delivered',
    fromSelf: false,
    body: id,
    seq,
  };
}

function notWired(operation: string): ClientApiFailureError {
  return new ClientApiFailureError({ kind: 'node-not-wired', operation, detail: 'test' });
}

/** 消息与会话的响应由测试决定何时返回；发送默认失败，可用 `rejectSend` 关掉。 */
class TestClient implements ClientApi {
  readonly pendingMessages = new Map<string, ReturnType<typeof deferred<readonly Message[]>>>();
  readonly pendingSends: Array<ReturnType<typeof deferred<Message>>> = [];
  readonly pendingPages: Array<{
    id: string;
    after: number | null;
    gate: ReturnType<typeof deferred<MessagePage>>;
  }> = [];

  startup(): Promise<Startup> {
    return Promise.reject(notWired('startup'));
  }

  conversations(): Promise<readonly []> {
    return Promise.resolve([]);
  }

  messages(conversationId: string): Promise<readonly Message[]> {
    const gate = deferred<readonly Message[]>();
    this.pendingMessages.set(conversationId, gate);
    return gate.promise;
  }

  messagesPage(conversationId: string, after?: number | null): Promise<MessagePage> {
    const gate = deferred<MessagePage>();
    this.pendingPages.push({ id: conversationId, after: after ?? null, gate });
    return gate.promise;
  }

  sendMessage(): Promise<Message> {
    const gate = deferred<Message>();
    this.pendingSends.push(gate);
    return gate.promise;
  }

  addContact(): Promise<Contact> {
    return Promise.reject(new Error('unused'));
  }

  contactCard(): Promise<string> {
    return Promise.resolve('<card>');
  }

  coinBalance(): Promise<CoinBalance> {
    return Promise.reject(new Error('unused'));
  }
}

let client: TestClient;

beforeEach(() => {
  client = new TestClient();
  attach(client);
  session.messages = [];
  session.messagesFailure = null;
  session.sendFailures = {};
  session.drafts = {};
  session.sending = {};
  session.selectedId = null;
  session.gap = null;
});

/** 一个会话的第一页请求（`after` 为 `null` 的那一条）。 */
function firstPage(id: string): ReturnType<typeof deferred<MessagePage>> | undefined {
  return client.pendingPages.find((page) => page.id === id && page.after === null)?.gate;
}

async function openWith(id: string, messages: Message[], next: number | null = null): Promise<void> {
  const opening = openConversation(id);
  firstPage(id)?.resolve({ messages, next });
  await opening;
}

describe('会话切换', () => {
  it('A 的响应晚于 B 回来时，不会覆盖 B 的对话', async () => {
    const openingA = openConversation('a');
    const openingB = openConversation('b');
    firstPage('b')?.resolve({ messages: [message('b1', 'b')], next: null });
    await openingB;
    firstPage('a')?.resolve({ messages: [message('a1', 'a')], next: null });
    await openingA;

    expect(session.selectedId).toBe('b');
    expect(session.messages.map((m) => m.id)).toEqual(['b1']);
  });

  it('只保留属于该会话的消息', async () => {
    await openWith('a', [message('a1', 'a'), message('x1', 'other')]);
    expect(session.messages.map((m) => m.id)).toEqual(['a1']);
  });
});

describe('分页', () => {
  it('取回的一页按历史序号落在推送消息之前，而不是接在末尾', async () => {
    await openWith('a', [message('a1', 'a', 1), message('a2', 'a', 2)], 2);
    // 请求发出之前就到的一条新消息：它的序号比要取的那一页都大。
    applyIncoming(message('a9', 'a', 9));
    expect(session.messages.map((m) => m.id)).toEqual(['a1', 'a2', 'a9']);

    const loading = loadMore();
    client.pendingPages
      .find((page) => page.id === 'a' && page.after === 2)
      ?.gate.resolve({
        messages: [message('a3', 'a', 3), message('a4', 'a', 4)],
        next: null,
      });
    await loading;

    expect(session.messages.map((m) => m.id)).toEqual(['a1', 'a2', 'a3', 'a4', 'a9']);
  });
});

describe('推送', () => {
  it('节点推来的消息直接出现在开着的会话里，不需要刷新', () => {
    session.selectedId = 'a';
    session.conversations = [
      {
        id: 'a',
        kind: 'direct',
        title: 'riya',
        subtitle: 'f',
        selfRole: 'member',
        lastMessageAtMs: null,
        locked: false,
      },
    ];

    applyIncoming(message('in-1', 'a'));

    expect(session.messages.map((m) => m.id)).toEqual(['in-1']);
    expect(session.conversations[0]?.lastMessageAtMs).toBe(1);
  });

  it('同一条消息重复推来只出现一次', () => {
    session.selectedId = 'a';
    session.messages = [];

    applyIncoming(message('in-1', 'a'));
    applyIncoming(message('in-1', 'a'));

    expect(session.messages).toHaveLength(1);
  });

  it('别的会话推来的消息不会插进当前对话', () => {
    session.selectedId = 'a';

    applyIncoming(message('in-1', 'b'));

    expect(session.messages).toHaveLength(0);
  });

  it('状态推进早于消息落地时不会丢：消息进列表时补上新状态', async () => {
    session.selectedId = 'a';
    const sending = sendMessage('a', 'hi');
    // 对端很快确认，推送比 sendMessage 的返回值先到。
    applyState({ conversationId: 'a', messageId: 'm1', state: 'delivered' });
    client.pendingSends[0]?.resolve(message('m1', 'a'));

    await sending;

    expect(session.messages[0]?.state).toBe('delivered');
  });

  it('会话快照晚回来时不会覆盖加载期间推来的消息', async () => {
    const opening = openConversation('a');
    applyIncoming(message('pushed', 'a'));
    firstPage('a')?.resolve({ messages: [message('snapshot', 'a')], next: null });
    await opening;

    expect(session.messages.map((m) => m.id)).toEqual(['snapshot', 'pushed']);
  });

  it('推送被丢掉时记下条数，界面据此说明记录可能不完整', () => {
    applyGap({ dropped: 3 });
    applyGap({ dropped: 2 });
    expect(session.gap).toBe(5);
  });

  it('状态推进就地改掉徽标，不重开会话', () => {
    session.selectedId = 'a';
    session.messages = [message('m1', 'a')];

    applyState({ conversationId: 'a', messageId: 'm1', state: 'delivered' });

    expect(session.messages[0]?.state).toBe('delivered');
  });
});

describe('发送', () => {
  it('失败时如实返回 false，并记在该会话名下', async () => {
    const sending = sendMessage('a', 'hi');
    client.pendingSends[0]?.reject(notWired('sendMessage'));

    await expect(sending).resolves.toBe(false);
    expect(session.sendFailures['a']?.kind).toBe('node-not-wired');
    expect(session.sending['a']).toBeUndefined();
  });

  it('同一条消息在途时不会发出第二份（组件重新挂载也绕不过）', async () => {
    const first = sendMessage('a', 'hi');
    const second = await sendMessage('a', 'hi');

    expect(second).toBe(false);
    expect(client.pendingSends).toHaveLength(1);
    client.pendingSends[0]?.resolve(message('m1', 'a'));
    await expect(first).resolves.toBe(true);
  });

  it('成功时只清掉刚发出去的那段，在途期间新写的字留着', async () => {
    session.drafts['a'] = 'first';
    const sending = sendMessage('a', 'first');
    session.drafts['a'] = 'first second';
    client.pendingSends[0]?.resolve(message('m1', 'a'));

    await expect(sending).resolves.toBe(true);
    expect(session.drafts['a']).toBe('first second');
  });

  it('发送失败后再切到别的会话，A 的失败与草稿都还在', async () => {
    session.drafts['a'] = 'hi';
    const sending = sendMessage('a', 'hi');
    client.pendingSends[0]?.reject(notWired('sendMessage'));
    await sending;

    await openWith('b', [message('b1', 'b')]);

    expect(session.sendFailures['a']?.kind).toBe('node-not-wired');
    expect(session.drafts['a']).toBe('hi');
  });
});
