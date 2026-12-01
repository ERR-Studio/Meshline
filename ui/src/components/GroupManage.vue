<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, ref } from 'vue';

import type { ClientApiFailure } from '../api/types';
import FailureBanner from './FailureBanner.vue';

// 群管理面板：改群名、增删成员。
//
// 这个组件**只在群主那里被渲染**（GroupView 里由 v-if 决定），所以「成员没有管理入口」是组件树里的
// 事实，不是把按钮置灰。授权仍在节点里：记录要群主密钥签名，签不出来就被拒绝。
const props = defineProps<{
  title: string;
  subtitle: string;
  members: readonly { id: string; label: string; isSelf: boolean }[];
  failure: ClientApiFailure | null;
  busy: boolean;
}>();

const emit = defineEmits<{
  rename: [name: string];
  add: [id: string];
  remove: [id: string];
}>();

const name = ref('');
const memberId = ref('');

const canRename = computed(() => name.value.trim().length > 0 && name.value.trim() !== props.title);
const canAdd = computed(() => memberId.value.trim().length > 0);

function onRename(): void {
  if (!canRename.value) {
    return;
  }
  emit('rename', name.value.trim());
  name.value = '';
}

function onAdd(): void {
  if (!canAdd.value) {
    return;
  }
  emit('add', memberId.value.trim());
  memberId.value = '';
}
</script>

<template>
  <section class="card manage">
    <h3>群管理 · 需要群主密钥</h3>
    <FailureBanner v-if="failure" :failure="failure" title="管理动作没有生效" />
    <form class="manage__row" @submit.prevent="onRename">
      <input v-model="name" type="text" placeholder="新的群名" :disabled="busy" />
      <button class="primary" type="submit" :disabled="busy || !canRename">改名</button>
    </form>
    <form class="manage__row" @submit.prevent="onAdd">
      <input v-model="memberId" type="text" placeholder="成员的身份标识（十六进制）" :disabled="busy" />
      <button class="primary" type="submit" :disabled="busy || !canAdd">加入</button>
    </form>
    <p class="empty__hint">
      入群确认复用线下公钥交换：先把对方的身份加为联系人，再把身份标识填进来。增删成员与改群名都要由
      群主密钥签名的记录，节点接受之后才生效。
    </p>
  </section>
</template>
