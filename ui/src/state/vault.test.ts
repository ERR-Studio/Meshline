// SPDX-License-Identifier: GPL-3.0-or-later
// 解锁屏的开关与两次尝试的结果。三条性质在这里被钉住：
//
// - 只有节点说「锁着」才进解锁屏；密钥库那条路上节点自己就打开了，界面看不到它。
// - 口令错了可以重输；文件变了（`vault-tampered`）不是重输能解决的，界面停下来。
// - 解锁成功之后把启动时被挡下的读补上，而不是让用户自己去点一遍。

import { beforeEach, describe, expect, it } from 'vitest';

import type { ClientApi } from '../api/client';
import { ClientApiFailureError } from '../api/errors';
import type {
  ClientApiFailure,
  CoinBalance,
  Contact,
  Conversation,
  Message,
  Startup,
} from '../api/types';
import { attach, boot, session, unlockVault } from './session';
import { vault } from './vault';

function snapshot(node: Startup['node']): Startup {
  return {
    role: {
      roles: ['client'],
      publicAddress: null,
      profileName: null,
      source: '/tmp/config.toml',
      origin: 'file',
    },
    capabilities: ['messaging'],
    nodeVersion: '0.0.0',
    provenance: node.running ? 'node' : 'unavailable',
    node,
    standIns: [],
  };
}

function failure(kind: ClientApiFailure['kind'], detail: string): ClientApiFailure {
  return { kind, operation: 'unlock', detail };
}

/** 每次启动返回哪一份快照、每次 unlock 怎么回答，都由这条测试决定。 */
class TestClient implements ClientApi {
  startCalls = 0;
  conversationCalls = 0;
  readonly unlocks: string[] = [];
  reply: () => Startup = () => snapshot({ running: true });
  unlockReply: (passphrase: string) => Promise<void> = () => Promise.resolve();

  startup(): Promise<Startup> {
    this.startCalls += 1;
    return Promise.resolve(this.reply());
  }

  conversations(): Promise<readonly Conversation[]> {
    this.conversationCalls += 1;
    return Promise.resolve([]);
  }

  messages(): Promise<readonly Message[]> {
    return Promise.resolve([]);
  }

  sendMessage(): Promise<Message> {
    return Promise.reject(new Error('unused'));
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

  unlock(passphrase: string): Promise<void> {
    this.unlocks.push(passphrase);
    return this.unlockReply(passphrase);
  }
}

let client: TestClient;

beforeEach(() => {
  client = new TestClient();
  attach(client);
  vault.lock = null;
  session.startup = null;
  session.startupFailure = null;
  session.conversations = [];
  session.conversationsFailure = null;
  session.selectedId = null;
});

describe('什么时候进解锁屏', () => {
  it('节点报锁着时，界面停在解锁屏，并且不去列会话', async () => {
    client.reply = () =>
      snapshot({ running: false, failure: 'the vault needs a passphrase', failureKind: 'vault-locked' });

    await boot();

    expect(vault.lock?.kind).toBe('vault-locked');
    expect(vault.lock?.operation).toBe('startup');
    expect(vault.lock?.detail).toBe('the vault needs a passphrase');
    expect(vault.setup).toBe(false);
    expect(client.conversationCalls).toBe(0);
  });

  it('密钥库那条路：节点自己起来了，这一屏不出现', async () => {
    await boot();

    expect(vault.lock).toBeNull();
    expect(vault.setup).toBe(false);
    expect(client.conversationCalls).toBe(1);
  });

  it('目录里还没有 vault.toml 时是「设口令」，界面要输两遍；有了之后只是「输口令」', async () => {
    client.reply = () =>
      snapshot({
        running: false,
        failure: 'no passphrase can be asked for',
        failureKind: 'vault-locked',
        vaultSetup: true,
      });

    await boot();
    expect(vault.setup).toBe(true);

    client.reply = () =>
      snapshot({ running: false, failure: 'locked', failureKind: 'vault-locked' });
    await boot();
    expect(vault.setup).toBe(false);
  });

  it('节点因为别的原因没起来，也只是普通失败，不问口令', async () => {
    client.reply = () =>
      snapshot({ running: false, failure: 'keystore is missing', failureKind: 'node-unavailable' });

    await boot();

    expect(vault.lock).toBeNull();
    expect(client.conversationCalls).toBe(1);
    expect(session.startup?.node.failureKind).toBe('node-unavailable');
  });
});

describe('两次尝试', () => {
  beforeEach(async () => {
    client.reply = () =>
      snapshot({ running: false, failure: 'locked', failureKind: 'vault-locked' });
    await boot();
  });

  it('口令错了：返回可以重输的那一类，界面继续停在解锁屏', async () => {
    client.unlockReply = () =>
      Promise.reject(
        new ClientApiFailureError(failure('vault-locked', 'the passphrase is wrong')),
      );

    const returned = await unlockVault('not-the-passphrase');

    expect(returned?.kind).toBe('vault-locked');
    expect(vault.lock?.kind).toBe('vault-locked');
    expect(client.startCalls).toBe(1);
  });

  it('文件变了：这一条不是重输能解决的，界面据此停下来', async () => {
    client.unlockReply = () => Promise.resolve();
    client.reply = () =>
      snapshot({
        running: false,
        failure: 'identity.key was truncated',
        failureKind: 'vault-tampered',
      });

    const returned = await unlockVault('the-right-one');

    expect(returned).toBeNull();
    expect(vault.lock?.kind).toBe('vault-tampered');
    expect(vault.lock?.detail).toBe('identity.key was truncated');
  });

  it('解锁成功之后接着启动：角色、会话列表都补上，口令不留在状态里', async () => {
    client.unlockReply = () => Promise.resolve();
    client.reply = () => snapshot({ running: true });

    await unlockVault('hunter2-but-long-enough');

    expect(client.unlocks).toEqual(['hunter2-but-long-enough']);
    expect(vault.lock).toBeNull();
    expect(client.startCalls).toBe(2);
    expect(client.conversationCalls).toBe(1);
    expect(session.startup?.node.running).toBe(true);
    expect(JSON.stringify(session)).not.toContain('hunter2');
  });
});
