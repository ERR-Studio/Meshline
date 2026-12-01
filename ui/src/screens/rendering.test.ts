// @vitest-environment jsdom
//
// 渲染期的守卫：Channel 视图挂载出来的 DOM 里没有输入控件。这条比「源文件里没有导入 Composer」
// 更强——即使有人给某个组件加了内部输入框，这里也会失败。私聊视图作为正对照。

import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';

import type { Conversation, SelfRole } from '../api/types';
import ChannelView from './ChannelView.vue';
import DirectChatView from './DirectChatView.vue';

function conversation(kind: Conversation['kind'], selfRole: SelfRole): Conversation {
  return {
    id: `c-${kind}`,
    kind,
    title: 't',
    subtitle: 's',
    selfRole,
    lastMessageAtMs: null,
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

  it('Channel 所有者视图同样没有输入控件（发布入口等节点接线后再做）', () => {
    const wrapper = mount(ChannelView, {
      props: { conversation: conversation('channel', 'owner') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(0);
  });

  it('私聊视图作为正对照，确实渲染出输入框', () => {
    const wrapper = mount(DirectChatView, {
      props: { conversation: conversation('direct', 'member') },
    });
    expect(wrapper.findAll('textarea')).toHaveLength(1);
  });
});
