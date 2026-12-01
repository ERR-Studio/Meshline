<script setup lang="ts">
import { computed } from 'vue';

import { publishMessage, session } from '../state/session';

// Channel 所有者侧的发布框。
//
// 它**不是**会话的发送入口：Composer 只接受 `ComposerGrant`，而 Channel 产不出该凭据（C-CONV-3）。
// 这条路径走 ClientApi 的 `publish`，只有掌握频道密钥的所有者能成功；订阅者的组件树里根本没有
// 这个组件——ChannelView 只在 `selfRole === 'owner'` 时挂它。
const props = defineProps<{ conversationId: string }>();

const busy = computed(() => session.sending[props.conversationId] === true);
const draft = computed({
  get: () => session.drafts[props.conversationId] ?? '',
  set: (value: string) => {
    session.drafts[props.conversationId] = value;
  },
});

const canPublish = computed(() => draft.value.trim().length > 0 && !busy.value);

async function publish(): Promise<void> {
  if (!canPublish.value) {
    return;
  }
  const text = draft.value.trim();
  if (await publishMessage(props.conversationId, text)) {
    draft.value = '';
  }
}
</script>

<template>
  <form class="composer publish" @submit.prevent="publish">
    <textarea v-model="draft" rows="1" placeholder="发布到 Channel（只有所有者能发布）"></textarea>
    <button class="primary" type="submit" :disabled="!canPublish">
      {{ busy ? '发布中' : '发布' }}
    </button>
  </form>
</template>
