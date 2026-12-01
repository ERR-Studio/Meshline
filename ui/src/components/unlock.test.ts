// SPDX-License-Identifier: GPL-3.0-or-later
// @vitest-environment jsdom
//
// 解锁屏本身：口令交出去之后立刻从字段里消失，不进 localStorage；口令错了可以再试，文件变了不再给
// 输入框。这是机械测试，能证明的是这几条界面行为，不是真机上的一次解锁——那要在没有密钥库的机器上
// 手动走一遍（见 PR 说明）。

import { flushPromises, mount } from '@vue/test-utils';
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
import { attach, session } from '../state/session';
import { vault } from '../state/vault';
import UnlockScreen from './UnlockScreen.vue';

function locked(kind: ClientApiFailure['kind'], detail: string): ClientApiFailure {
  return { kind, operation: 'startup', detail };
}

function snapshot(running: boolean): Startup {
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
    provenance: running ? 'node' : 'unavailable',
    node: { running },
    standIns: [],
  };
}

class TestClient implements ClientApi {
  readonly unlocks: string[] = [];
  unlockReply: () => Promise<void> = () => Promise.resolve();

  startup(): Promise<Startup> {
    return Promise.resolve(snapshot(true));
  }

  conversations(): Promise<readonly Conversation[]> {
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
    return this.unlockReply();
  }
}

let client: TestClient;

beforeEach(() => {
  client = new TestClient();
  attach(client);
  vault.lock = null;
  vault.setup = false;
  session.startup = null;
  session.startupFailure = null;
  session.conversations = [];
  session.selectedId = null;
  localStorage.clear();
});

describe('解锁屏', () => {
  it('口令错了：字段清空、给出原因、可以再试，口令不留在扩展存储里', async () => {
    client.unlockReply = () =>
      Promise.reject(
        new ClientApiFailureError({
          kind: 'vault-locked',
          operation: 'unlock',
          detail: 'the vault passphrase for /tmp/x is wrong; nothing was decrypted',
        }),
      );
    const wrapper = mount(UnlockScreen, {
      props: { failure: locked('vault-locked', 'the vault needs a passphrase') },
    });

    const input = wrapper.find('input[type="password"]');
    await input.setValue('not-the-passphrase');
    await wrapper.find('form').trigger('submit');
    await flushPromises();

    expect(client.unlocks).toEqual(['not-the-passphrase']);
    expect((wrapper.find('input[type="password"]').element as HTMLInputElement).value).toBe('');
    expect(wrapper.text()).toContain('the vault passphrase for /tmp/x is wrong');
    expect(wrapper.text()).toContain('已经试了 1 次');
    expect(localStorage.length).toBe(0);
    expect(wrapper.html()).not.toContain('not-the-passphrase');
  });

  it('打开这一屏就把光标放进口令框', () => {
    const wrapper = mount(UnlockScreen, {
      props: { failure: locked('vault-locked', 'the vault needs a passphrase') },
      attachTo: document.body,
    });

    expect(document.activeElement).toBe(wrapper.find('input[type="password"]').element);
    wrapper.unmount();
  });

  it('文件变了：不给输入框，也不暗示重输能解决', () => {
    const wrapper = mount(UnlockScreen, {
      props: {
        failure: locked('vault-tampered', 'identity.key was truncated, edited, or written under another key'),
      },
    });

    expect(wrapper.findAll('input')).toHaveLength(0);
    expect(wrapper.text()).toContain('本端状态文件变了');
    expect(wrapper.text()).toContain('重输口令不会打开它');
    expect(wrapper.text()).toContain('identity.key was truncated');
  });

  it('解锁成功：口令交给节点一次，字段清空，启动接着走完', async () => {
    const wrapper = mount(UnlockScreen, {
      props: { failure: locked('vault-locked', 'the vault needs a passphrase') },
    });

    await wrapper.find('input[type="password"]').setValue('the-right-passphrase');
    await wrapper.find('form').trigger('submit');
    await flushPromises();

    expect(client.unlocks).toEqual(['the-right-passphrase']);
    expect(vault.lock).toBeNull();
    expect(session.startup?.node.running).toBe(true);
    expect((wrapper.find('input[type="password"]').element as HTMLInputElement).value).toBe('');
    expect(wrapper.html()).not.toContain('the-right-passphrase');
  });

  it('第一次设口令：两次不一致就不交给节点，一致时只交一次', async () => {
    vault.setup = true;
    const wrapper = mount(UnlockScreen, {
      props: { failure: locked('vault-locked', 'this directory has no passphrase yet') },
    });
    const inputs = wrapper.findAll('input[type="password"]');

    await inputs[0]?.setValue('a-passphrase-to-remember');
    await inputs[1]?.setValue('a-passphrase-to-remembr');
    await wrapper.find('form').trigger('submit');
    await flushPromises();

    expect(client.unlocks).toEqual([]);
    expect(wrapper.text()).toContain('两次输入不一样');

    await inputs[0]?.setValue('a-passphrase-to-remember');
    await inputs[1]?.setValue('a-passphrase-to-remember');
    await wrapper.find('form').trigger('submit');
    await flushPromises();

    expect(client.unlocks).toEqual(['a-passphrase-to-remember']);
    expect(vault.setup).toBe(false);
    expect(wrapper.html()).not.toContain('a-passphrase-to-remember');
  });

  it('空白口令不会被送出去', async () => {
    const wrapper = mount(UnlockScreen, {
      props: { failure: locked('vault-locked', 'the vault needs a passphrase') },
    });

    await wrapper.find('form').trigger('submit');
    await flushPromises();

    expect(client.unlocks).toEqual([]);
  });
});
