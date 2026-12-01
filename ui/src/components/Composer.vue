<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, ref } from 'vue';

import type { ComposerGrant } from '../domain/capability';
import { session } from '../state/session';

// 这个组件只收 ComposerGrant：它是「本端在这个会话里可以发言」的凭据，只能由
// domain/capability.ts 的 composerGrant() 产出，Channel 永远产不出它（C-CONV-3）。
//
// 草稿存在会话名下（session.drafts），不是组件内部：切走再切回来草稿还在，发送失败时也不会被吃掉。
// deliver 只负责把字交出去并返回是否真的送到了节点；成功时由 store 清掉草稿。
const props = defineProps<{
  grant: ComposerGrant;
  draftKey: string;
  deliver: (body: string) => Promise<boolean>;
}>();

const sending = computed(() => session.sending[props.draftKey] === true);
const composing = ref(false);

const draft = computed({
  get: () => session.drafts[props.draftKey] ?? '',
  set: (value: string) => {
    session.drafts[props.draftKey] = value;
  },
});

async function send(): Promise<void> {
  const text = draft.value.trim();
  if (text.length === 0 || sending.value) {
    return;
  }
  // 在途标记由 store 按会话持有：组件重新挂载也绕不过它，同一段字不会被发两次。
  await props.deliver(text);
}

function onEnter(event: KeyboardEvent): void {
  // 输入法确认候选词时也会发 Enter，WebKit 上那一下通常是 keyCode 229 且 isComposing 已为 false；
  // 因此三种信号都要看，否则确认候选词会把还没上屏的内容发出去。
  if (composing.value || event.isComposing || event.keyCode === 229) {
    return;
  }
  event.preventDefault();
  void send();
}
</script>

<template>
  <form class="composer" @submit.prevent="send">
    <textarea
      v-model="draft"
      rows="1"
      :placeholder="grant.kind === 'group' ? '发送到群组' : '发送到私聊'"
      @compositionstart="composing = true"
      @compositionend="composing = false"
      @keydown.enter.exact="onEnter"
    ></textarea>
    <button class="primary" type="submit" :disabled="sending || draft.trim().length === 0">
      {{ sending ? '发送中' : '发送' }}
    </button>
  </form>
</template>
