// SPDX-License-Identifier: GPL-3.0-or-later
// @vitest-environment jsdom
//
// 渲染期的守卫：Channel 视图挂载出来的 DOM 里没有输入控件。这条比「源文件里没有导入 Composer」
// 更强——即使有人给某个组件加了内部输入框，这里也会失败。私聊视图作为正对照。
//
// 这些性质**不依赖后端**：断言给的是组件的 props，所以换成真节点之后照样成立（真节点路径目前只
// 产出私聊会话；Channel 会话要等节点的 channel 能力接进外壳）。三态徽标同理，见文件末尾。

import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';

import type { Conversation, Message, MessageState, SelfRole } from '../api/types';
import MessageList from '../components/MessageList.vue';
import ChannelView from './ChannelView.vue';
import DirectChatView from './DirectChatView.vue';

function conversation(
  kind: Conversation['kind'],
  selfRole: SelfRole,
  locked = false,
): Conversation {
  return {
    id: `c-${kind}`,
    kind,
    title: 't',
    subtitle: 's',
    selfRole,
    lastMessageAtMs: null,
    locked,
  };
}

describe('渲染结果', () => {
  it('Channel 视图里没有任何 textarea 或 input', () => {
    const wrapper = mount(ChannelView, {
      props: { conversation: conversation('channel', 'subscriber') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(0);
    expect(wrapper.findAll('input')).toHaveLength(0);
    expect(wrapper.text()).toContain('订阅者只能接收');
  });

  it('Channel 所有者视图有发布框，但订阅者视图没有（发布入口接的是频道密钥，不是会话发送）', () => {
    const owner = mount(ChannelView, {
      props: { conversation: conversation('channel', 'owner') },
    });
    expect(owner.findAll('textarea')).toHaveLength(1);
    expect(owner.text()).toContain('发布');
    // 正对照：同一条 Channel 换成订阅者，输入控件一个都不剩。
    const subscriber = mount(ChannelView, {
      props: { conversation: conversation('channel', 'subscriber') },
    });
    expect(subscriber.findAll('textarea')).toHaveLength(0);
  });

  it('钥匙不在本端时 Channel 说明要重新拿到钥匙，且没有任何发布入口', () => {
    for (const selfRole of ['owner', 'subscriber'] as const) {
      const wrapper = mount(ChannelView, {
        props: { conversation: conversation('channel', selfRole, true) },
      });
      // 会话没有消失：标题与历史列表都在，只是收发不了。
      expect(wrapper.text()).toContain('这个频道的钥匙不在本端');
      expect(wrapper.text()).toContain('重新订阅');
      expect(wrapper.findAll('textarea')).toHaveLength(0);
      expect(wrapper.findComponent(MessageList).exists()).toBe(true);
    }
  });

  it('私聊视图作为正对照，确实渲染出输入框', () => {
    const wrapper = mount(DirectChatView, {
      props: { conversation: conversation('direct', 'member') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(1);
  });

  it('三种消息状态各自渲染成自己的徽标，没有第四种', () => {
    const states: MessageState[] = ['localPendingChain', 'onChainPendingDelivery', 'delivered'];
    const messages: Message[] = states.map((state, index) => ({
      id: `m${index}`,
      conversationId: 'c-direct',
      senderLabel: 'riya',
      sentAtMs: 1_796_106_945_000,
      state,
      fromSelf: index < 2,
      body: state,
      seq: index + 1,
    }));
    const wrapper = mount(MessageList, { props: { messages, failure: null } });

    expect(wrapper.findAll('.state')).toHaveLength(3);
    for (const label of ['本地待上链', '已上链待投递', '已投递']) {
      expect(wrapper.text()).toContain(label);
    }
  });
});
