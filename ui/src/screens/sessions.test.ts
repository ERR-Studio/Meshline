// SPDX-License-Identifier: GPL-3.0-or-later
// @vitest-environment jsdom
//
// 群组与 Channel 的视图：从节点的真实形状渲染，管理控件只对群主存在，Channel 订阅者的组件树里没有
// 输入框。
//
// 「真实形状」指的是 `ClientApi` 的两个读接口给出的 DTO：会话详情（成员、所有者、本端位置）与按游标
// 翻页的历史。测试里的后端把这些原样给出，视图不自己拼成员或消息。

import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it } from 'vitest';

import type { ClientApi } from '../api/client';
import type {
  CoinBalance,
  Contact,
  Conversation,
  ConversationDetail,
  Message,
  MessagePage,
  Startup,
} from '../api/types';
import ChannelView from '../screens/ChannelView.vue';
import GroupView from '../screens/GroupView.vue';
import {
  applyIncoming,
  attach,
  createGroup,
  loadMore,
  openConversation,
  session,
} from '../state/session';

const GROUP = 'group:aa11bb22cc33dd44ee55ff6677889900aa11bb22cc33dd44ee55ff6677889900';
const CHANNEL = 'channel:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff';

function message(id: string, conversationId: string, body: string): Message {
  return {
    id,
    conversationId,
    senderLabel: 'riya',
    sentAtMs: 1_796_106_945_000,
    state: 'delivered',
    fromSelf: false,
    body,
    seq: 1,
  };
}

/** 一个只回答这两个读接口的后端：形状与节点给出的完全一致。 */
class NodeShapedClient implements ClientApi {
  readonly pages: MessagePage[] = [];
  detail: ConversationDetail | null = null;

  startup(): Promise<Startup> {
    return Promise.reject(new Error('unused'));
  }

  conversations(): Promise<readonly Conversation[]> {
    return Promise.resolve([]);
  }

  messages(): Promise<readonly Message[]> {
    return Promise.resolve([]);
  }

  sendMessage(): Promise<Message> {
    return Promise.resolve(message('sent', GROUP, 'sent'));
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

  created: ConversationDetail | null = null;

  createGroup(): Promise<ConversationDetail> {
    return this.created === null ? Promise.reject(new Error('unused')) : Promise.resolve(this.created);
  }

  messagesPage(): Promise<MessagePage> {
    return Promise.resolve(this.pages.shift() ?? { messages: [], next: null });
  }

  conversation(): Promise<ConversationDetail> {
    return this.detail === null ? Promise.reject(new Error('no detail')) : Promise.resolve(this.detail);
  }
}

function conversation(kind: Conversation['kind'], selfRole: Conversation['selfRole']): Conversation {
  return {
    id: kind === 'channel' ? CHANNEL : GROUP,
    kind,
    title: kind === 'channel' ? 'Meshline 公告' : '海图小组',
    subtitle: kind === 'channel' ? '2 位订阅者' : '3 位成员',
    selfRole,
    lastMessageAtMs: 1_796_106_945_000,
    locked: false,
  };
}

let client: NodeShapedClient;

beforeEach(() => {
  client = new NodeShapedClient();
  attach(client);
  session.messages = [];
  session.messagesFailure = null;
  session.nextCursor = null;
  session.moreFailure = null;
  session.loadingMore = false;
  session.detail = null;
  session.detailFailure = null;
  session.selectedId = null;
  session.sendFailures = {};
});

describe('群视图', () => {
  it('成员与消息都来自节点：详情给出成员，历史按游标取', async () => {
    client.detail = {
      id: GROUP,
      kind: 'group',
      title: '海图小组',
      selfRole: 'owner',
      owner: 'aa11',
      members: [
        { id: 'aa11', label: '我', isSelf: true },
        { id: 'bb22', label: 'riya', isSelf: false },
      ],
    };
    client.pages.push({ messages: [message('m1', GROUP, '第一页')], next: 7 });
    await openConversation(GROUP);

    const wrapper = mount(GroupView, { props: { conversation: conversation('group', 'owner') } });
    expect(wrapper.text()).toContain('riya');
    expect(wrapper.text()).toContain('成员 · 2');
    expect(wrapper.text()).toContain('第一页');
  });

  it('群主看得到管理入口，成员看不到（不是灰掉，是不存在）', () => {
    const owner = mount(GroupView, { props: { conversation: conversation('group', 'owner') } });
    expect(owner.findComponent({ name: 'GroupManage' }).exists()).toBe(true);
    expect(owner.text()).toContain('改名');

    const member = mount(GroupView, { props: { conversation: conversation('group', 'member') } });
    expect(member.findComponent({ name: 'GroupManage' }).exists()).toBe(false);
    expect(member.text()).not.toContain('改名');
    expect(member.text()).toContain('本端不是群主');
    // 成员照样能发言：群内发送是权限矩阵放行的。
    expect(member.findAll('textarea')).toHaveLength(1);
  });

  it('群里收到的新消息直接接在开着的对话后面，不需要刷新', async () => {
    client.detail = {
      id: GROUP,
      kind: 'group',
      title: '海图小组',
      selfRole: 'member',
      owner: 'aa11',
      members: [{ id: 'bb22', label: 'riya', isSelf: true }],
    };
    client.pages.push({ messages: [message('m1', GROUP, '旧的一条')], next: null });
    await openConversation(GROUP);

    const wrapper = mount(GroupView, { props: { conversation: conversation('group', 'member') } });
    applyIncoming(message('m2', GROUP, '刚到的'));
    await wrapper.vm.$nextTick();

    const bodies = wrapper.findAll('.bubble').map((node) => node.text());
    expect(bodies).toEqual(['旧的一条', '刚到的']);
  });

  it('翻页用节点的游标：下一页接在后面，重复的不再插一遍', async () => {
    client.pages.push({ messages: [message('m1', GROUP, '一')], next: 1 });
    client.pages.push({ messages: [message('m1', GROUP, '一'), message('m2', GROUP, '二')], next: null });
    await openConversation(GROUP);

    expect(session.messages.map((item) => item.id)).toEqual(['m1']);
    expect(session.nextCursor).toBe(1);

    await loadMore();

    expect(session.messages.map((item) => item.id)).toEqual(['m1', 'm2']);
    expect(session.nextCursor).toBeNull();
  });
});

describe('新建会话', () => {
  it('建成之后列表刷新，界面拿到的是节点给的会话标识', async () => {
    client.detail = {
      id: GROUP,
      kind: 'group',
      title: '海图小组',
      selfRole: 'owner',
      owner: 'aa11',
      members: [{ id: 'aa11', label: '我', isSelf: true }],
    };
    client.created = client.detail;

    const id = await createGroup('海图小组', ['bb22']);

    expect(id).toBe(GROUP);
    expect(session.createFailure).toBeNull();
  });
});

describe('Channel 视图', () => {
  it('订阅者的组件树里没有输入框，也没有发布框', () => {
    const wrapper = mount(ChannelView, {
      props: { conversation: conversation('channel', 'subscriber') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(0);
    expect(wrapper.findAll('input')).toHaveLength(0);
    expect(wrapper.text()).toContain('订阅者只能接收');
  });

  it('所有者有发布框，但它不是会话的发送入口（走 publish）', () => {
    const wrapper = mount(ChannelView, {
      props: { conversation: conversation('channel', 'owner') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(1);
    expect(wrapper.find('.composer.publish').exists()).toBe(true);
    // 订阅者侧的只读说明不会出现在所有者视图里。
    expect(wrapper.text()).not.toContain('订阅者只能接收');
  });
});
