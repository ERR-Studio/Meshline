<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { ClientApiFailure, Message } from '../api/types';
import EmptyState from './EmptyState.vue';
import FailureBanner from './FailureBanner.vue';
import MessageBubble from './MessageBubble.vue';

// 消息列表只管显示。历史来自节点的盘上，所以空状态说的是「这个会话还没有消息」，不是「本次运行以来」。
defineProps<{
  messages: readonly Message[];
  failure: ClientApiFailure | null;
  /** 还有没有下一页历史。 */
  hasMore?: boolean;
  /** 下一页的失败原因；与整页读取失败分开显示。 */
  moreFailure?: ClientApiFailure | null;
  loadingMore?: boolean;
}>();

defineEmits<{ more: [] }>();
</script>

<template>
  <div class="transcript">
    <FailureBanner v-if="failure" :failure="failure" title="消息读取失败" />
    <EmptyState
      v-if="!failure && messages.length === 0"
      title="这个会话还没有消息"
      hint="历史由本机节点写在数据目录里：发过或收到过的消息重启之后仍然在。一条消息都没有时这里保持为空，不会显示样本。"
    />
    <MessageBubble v-for="message in messages" :key="message.id" :message="message" />
    <div v-if="hasMore" class="more">
      <FailureBanner v-if="moreFailure" :failure="moreFailure" title="更晚的消息读取失败" />
      <button class="ghost" type="button" :disabled="loadingMore" @click="$emit('more')">
        {{ loadingMore ? '读取中…' : '加载更多消息' }}
      </button>
    </div>
  </div>
</template>
