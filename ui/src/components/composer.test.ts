// @vitest-environment jsdom
//
// 输入框的两条行为：失败不清草稿、组字期间的回车不提交。

import { mount } from '@vue/test-utils';
import { describe, expect, it, vi } from 'vitest';

import Composer from './Composer.vue';

async function type(wrapper: ReturnType<typeof mount>, text: string): Promise<void> {
  const textarea = wrapper.find('textarea');
  await textarea.setValue(text);
}

describe('Composer', () => {
  it('发送失败时保留草稿', async () => {
    const deliver = vi.fn().mockResolvedValue(false);
    const wrapper = mount(Composer, { props: { grant: { kind: 'direct' }, deliver } });
    await type(wrapper, '还没发出去的这句话');

    await wrapper.find('form').trigger('submit');

    expect(deliver).toHaveBeenCalledWith('还没发出去的这句话');
    expect(wrapper.find('textarea').element.value).toBe('还没发出去的这句话');
  });

  it('发送成功后才清空草稿', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = mount(Composer, { props: { grant: { kind: 'group' }, deliver } });
    await type(wrapper, 'hello');

    await wrapper.find('form').trigger('submit');

    expect(wrapper.find('textarea').element.value).toBe('');
  });

  it('输入法组字期间的回车不提交', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = mount(Composer, { props: { grant: { kind: 'direct' }, deliver } });
    await type(wrapper, 'ni');
    await wrapper.find('textarea').trigger('compositionstart');

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });

    expect(deliver).not.toHaveBeenCalled();
    expect(wrapper.find('textarea').element.value).toBe('ni');
  });

  it('组字结束后的回车照常提交', async () => {
    const deliver = vi.fn().mockResolvedValue(true);
    const wrapper = mount(Composer, { props: { grant: { kind: 'direct' }, deliver } });
    await type(wrapper, '你好');
    await wrapper.find('textarea').trigger('compositionstart');
    await wrapper.find('textarea').trigger('compositionend');

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' });

    expect(deliver).toHaveBeenCalledWith('你好');
  });
});
