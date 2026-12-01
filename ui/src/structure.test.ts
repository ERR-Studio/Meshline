// 结构性约束的守卫：Channel 没有回复入口这件事必须在组件树里成立，而不是靠 CSS 隐藏。
// 这里直接读源文件，断言只有私聊与群组视图引用了 Composer 组件。

import { readFileSync, readdirSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const screens = new URL('./screens/', import.meta.url);
const composerImport = "from '../components/Composer.vue'";

function source(name: string): string {
  return readFileSync(new URL(name, screens), 'utf8');
}

describe('组件树', () => {
  it('只有私聊与群组视图引入 Composer', () => {
    const importers = readdirSync(screens)
      .filter((name) => name.endsWith('.vue'))
      .filter((name) => source(name).includes(composerImport))
      .sort();
    expect(importers).toEqual(['DirectChatView.vue', 'GroupView.vue']);
  });

  it('Channel 视图里没有任何输入框控件', () => {
    const channel = source('ChannelView.vue');
    expect(channel).not.toContain(composerImport);
    expect(channel).not.toMatch(/<textarea|<input/);
  });
});
