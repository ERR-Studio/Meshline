// 会话状态的并发与失败路径。这里的 TestClient 只是测试替身，用于控制响应时机；
// 产品里唯一的实现仍然在 Rust 侧（StandInClientApi）。

import { beforeEach, describe, expect, it } from 'vitest';

import type { ClientApi } from '../api/client';
import { ClientApiFailureError } from '../api/errors';
import type { CoinBalance, Contact, Message, Startup } from '../api/types';
import { attach, openConversation, sendMessage, session } from './session';

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function message(id: string, conversationId: string): Message {
  return {
    id,
    conversationId,
    senderLabel: 'x',
    sentAtMs: 1,
    state: 'delivered',
    fromSelf: false,
    body: id,
  };
}

class TestClient implements ClientApi {
  readonly pending = new Map<string, ReturnType<typeof deferred<readonly Message[]>>>();

  startup(): Promise<Startup> {
    throw new ClientApiFailureError({
      kind: 'node-not-wired',
      operation: 'startup',
      detail: 'test',
    });
  }

  conversations(): Promise<readonly []> {
    return Promise.resolve([]);
  }

  messages(conversationId: string): Promise<readonly Message[]> {
    const gate = deferred<readonly Message[]>();
    this.pending.set(conversationId, gate);
    return gate.promise;
  }

  sendMessage(): Promise<Message> {
    return Promise.reject(
      new ClientApiFailureError({ kind: 'node-not-wired', operation: 'sendMessage', detail: 'test' }),
    );
  }

  addContact(): Promise<Contact> {
    return Promise.reject(new Error('unused'));
  }

  coinBalance(): Promise<CoinBalance> {
    return Promise.reject(new Error('unused'));
  }
}

beforeEach(() => {
  session.messages = [];
  session.messagesFailure = null;
  session.sendFailures = {};
  session.drafts = {};
  session.selectedId = null;
  attach(new TestClient());
});

describe('会话切换', () => {
  it('A 的响应晚于 B 回来时，不会覆盖 B 的对话', async () => {
    const client = new TestClient();
    attach(client);
    const openingA = openConversation('a');
    const openingB = openConversation('b');
    client.pending.get('b')?.resolve([message('b1', 'b')]);
    await openingB;
    client.pending.get('a')?.resolve([message('a1', 'a')]);
    await openingA;

    expect(session.selectedId).toBe('b');
    expect(session.messages.map((m) => m.id)).toEqual(['b1']);
  });

  it('只保留属于该会话的消息', async () => {
    const client = new TestClient();
    attach(client);
    const opening = openConversation('a');
    client.pending.get('a')?.resolve([message('a1', 'a'), message('x1', 'other')]);
    await opening;

    expect(session.messages.map((m) => m.id)).toEqual(['a1']);
  });
});

describe('发送', () => {
  it('失败时如实返回 false，并记在该会话名下', async () => {
    session.selectedId = 'a';
    await expect(sendMessage('a', 'hi')).resolves.toBe(false);
    expect(session.sendFailures['a']?.kind).toBe('node-not-wired');
  });

  it('发送失败后再切到别的会话，A 的失败仍然留着', async () => {
    session.selectedId = 'a';
    await sendMessage('a', 'hi');

    const client = new TestClient();
    attach(client);
    const openingB = openConversation('b');
    client.pending.get('b')?.resolve([message('b1', 'b')]);
    await openingB;

    expect(session.sendFailures['a']?.kind).toBe('node-not-wired');
    expect(session.drafts['a']).toBeUndefined();
  });
});
