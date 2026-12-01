<script setup lang="ts">
import { ref } from 'vue';

import type { ComposerGrant } from '../domain/capability';

// 这个组件只收 ComposerGrant：它是「本端在这个会话里可以发言」的凭据，只能由
// domain/capability.ts 的 composerGrant() 产出，Channel 永远产不出它（C-CONV-3）。
defineProps<{ grant: ComposerGrant }>();
const emit = defineEmits<{ submit: [body: string] }>();

const body = ref('');

function send(): void {
  const text = body.value.trim();
  if (text.length === 0) {
    return;
  }
  emit('submit', text);
  body.value = '';
}
</script>

<template>
  <form class="composer" @submit.prevent="send">
    <textarea
      v-model="body"
      rows="1"
      :placeholder="grant.kind === 'group' ? '发送到群组' : '发送到私聊'"
      @keydown.enter.exact.prevent="send"
    ></textarea>
    <button class="primary" type="submit" :disabled="body.trim().length === 0">发送</button>
  </form>
</template>
