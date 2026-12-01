<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, ref } from 'vue';

import FailureBanner from './FailureBanner.vue';
import { createChannel, createGroup, session } from '../state/session';

// 新建群组与新建 Channel。
//
// 成员与订阅者用身份标识填写：入群确认复用线下公钥交换（先把对方加为联系人），规格不设中心群目录，
// 所以没有「搜索用户」这一栏。建好的会话出现在列表里，群管理由群主密钥授权。
const name = ref('');
const people = ref('');
const busy = ref(false);

const ids = computed(() =>
  people.value
    .split(/[\s,，]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0),
);
const ready = computed(() => name.value.trim().length > 0 && !busy.value);

async function run(kind: 'group' | 'channel'): Promise<void> {
  if (!ready.value) {
    return;
  }
  busy.value = true;
  const created =
    kind === 'group'
      ? await createGroup(name.value.trim(), ids.value)
      : await createChannel(name.value.trim(), ids.value);
  busy.value = false;
  if (created !== null) {
    name.value = '';
    people.value = '';
  }
}
</script>

<template>
  <div class="card">
    <h3>新建群组 / Channel</h3>
    <p class="empty__hint">
      群组是多成员会话：成员之间都能发。Channel 是单向广播：只有所有者能发布，订阅者只能接收。两者都
      由线下确认过的身份组成，没有中心目录可搜。
    </p>
    <form class="field" @submit.prevent="run('group')">
      <label for="session-name">名字</label>
      <input id="session-name" v-model="name" type="text" autocomplete="off" placeholder="例如：海图小组" />
      <label for="session-people">成员身份标识（空格或逗号分隔）</label>
      <input
        id="session-people"
        v-model="people"
        class="mono"
        type="text"
        autocomplete="off"
        spellcheck="false"
        placeholder="十六进制身份标识"
      />
      <div class="row">
        <button class="primary" type="submit" :disabled="!ready">建群组</button>
        <button class="ghost" type="button" :disabled="!ready" @click="run('channel')">建 Channel</button>
      </div>
    </form>
    <FailureBanner :failure="session.createFailure" title="没有建成" />
  </div>
</template>
