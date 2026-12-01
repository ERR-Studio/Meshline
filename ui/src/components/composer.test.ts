// @vitest-environment jsdom
//
// 输入框的三条行为：失败不清草稿、发送中不重发、组字期间（含 WebKit 的 keyCode 229）的回车不提交。

import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { session } from '../state/session';
import Composer from './Composer.vue';

function composer(deliver: (body: string) => Promise<boolean>) {
  return mount(Composer, {
    props: { grant: { kind: 'direct' as const }, draftKey: 'conv-a', deliver },
  });
}

beforeEach(() => {
  session.drafts = {};
});

describe('Composer', () => {
  it('发送失败时草稿留在会话名下', async () => {
    const deliver = vi.fn().mockResolvedValue(false);
    const wrapper = composer(deliver);
    await wrapper.find('textarea').setValue('还没发出去的这句话');

    await wrapper.find('form').trigger('submit');

    expect(deliver).toHaveBeenCalledWith('还没发出去的这句话');
    expect(session.drafts['conv-a']).toBe('还没发出去的这句话');
    expect(wrapper.find('textarea').element.value).toBe('还没发出去的这句话');
  });

  it('草稿跟着会话走，不跟着组件实例走', async () => {
    session.drafts['conv-a'] = '写给 A 的话';
    const wrapper = composer(vi.fn().mockResolvedValue(true));

    expect(wrapper.find('textarea').element.value).toBe('写给 A 的话');
  });

  it('发送在途时再按回车不会重发', async () => {
    let release: (value: boolean) => void = () => {};
    const deliver = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          release = resolve;
        }),
    );
    const wrapper = composer(deliver);
    await wrapper.find('textarea').setValue('只该发一次');
    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });
    await wrapper.find('form').trigger('submit');

    expect(deliver).toHaveBeenCalledTimes(1);
    release(true);
  });

  it('输入法组字期间的回车不提交', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = composer(deliver);
    await wrapper.find('textarea').setValue('ni');
    await wrapper.find('textarea').trigger('compositionstart');

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });

    expect(deliver).not.toHaveBeenCalled();
    expect(wrapper.find('textarea').element.value).toBe('ni');
  });

  it('WebKit 上的 keyCode 229（确认候选词）也不提交', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = composer(deliver);
    await wrapper.find('textarea').setValue('你好');

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter', keyCode: 229 });

    expect(deliver).not.toHaveBeenCalled();
  });

  it('组字结束后的回车照常提交', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = composer(deliver);
    await wrapper.find('textarea').setValue('你好');
    await wrapper.find('textarea').trigger('compositionstart');
    await wrapper.find('textarea').trigger('compositionend');

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });

    expect(deliver).toHaveBeenCalledWith('你好');
  });
});
