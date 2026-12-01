// SPDX-License-Identifier: GPL-3.0-or-later
// 结构性约束的守卫：Channel 没有回复入口这件事必须在组件树里成立，而不是靠 CSS 隐藏。
// 这里直接读源文件，断言只有私聊与群组视图引用了 Composer 组件。
//
// 这条性质与后端无关（Composer 只由 `composerGrant()` 的凭据打开，Channel 产不出该凭据），所以
// 后端从替身换成真节点之后它依旧成立，断言也没有一条依赖样本数据。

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

  it('Channel 视图不引入 Composer，输入控件只在所有者分支里', () => {
    const channel = source('ChannelView.vue');
    expect(channel).not.toContain(composerImport);
    // 所有者侧的发布框是另一个组件，而且只在 `owner`（所有者、且本端有钥匙）时挂载；订阅者的组件树里
    // 没有它，也就没有输入框。
    expect(channel).toContain("from '../components/ChannelPublish.vue'");
    expect(channel).toContain('<ChannelPublish v-else-if="owner"');
    // 钥匙不在本端的时候先出「需要重新拿到钥匙」这一条，而不是让会话看起来能发。
    expect(channel).toContain('v-if="locked"');
    const publish = readFileSync(new URL('../components/ChannelPublish.vue', screens), 'utf8');
    expect(publish).toContain('<textarea');
  });
});
