<script setup lang="ts">
import { ref } from 'vue';

import type { ComposerGrant } from '../domain/capability';

// 这个组件只收 ComposerGrant：它是「本端在这个会话里可以发言」的凭据，只能由
// domain/capability.ts 的 composerGrant() 产出，Channel 永远产不出它（C-CONV-3）。
//
// deliver 返回是否真的送到了节点。只有成功才清空草稿：发送失败时用户的字不该被吃掉。
const props = defineProps<{
  grant: ComposerGrant;
  deliver: (body: string) => Promise<boolean>;
}>();

const body = ref('');
const composing = ref(false);

async function send(): Promise<void> {
  const text = body.value.trim();
  if (text.length === 0) {
    return;
  }
  if (await props.deliver(text)) {
    body.value = '';
  }
}

function onEnter(event: KeyboardEvent): void {
  // 输入法确认候选词时也会发 Enter。组字期间不提交，否则会把还没上屏的内容发出去。
  if (composing.value || event.isComposing) {
    return;
  }
  event.preventDefault();
  void send();
}
</script>

<template>
  <form class="composer" @submit.prevent="send">
    <textarea
      v-model="body"
      rows="1"
      :placeholder="grant.kind === 'group' ? '发送到群组' : '发送到私聊'"
      @compositionstart="composing = true"
      @compositionend="composing = false"
      @keydown.enter.exact="onEnter"
    ></textarea>
    <button class="primary" type="submit" :disabled="body.trim().length === 0">发送</button>
  </form>
</template>
