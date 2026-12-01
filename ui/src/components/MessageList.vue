<script setup lang="ts">
import type { ClientApiFailure, Message } from '../api/types';
import EmptyState from './EmptyState.vue';
import FailureBanner from './FailureBanner.vue';
import MessageBubble from './MessageBubble.vue';

defineProps<{ messages: readonly Message[]; failure: ClientApiFailure | null }>();
</script>

<template>
  <div class="transcript">
    <FailureBanner v-if="failure" :failure="failure" title="消息读取失败" />
    <EmptyState
      v-if="!failure && messages.length === 0"
      title="本次运行以来还没有消息"
      hint="会话已建立，但没有任何一端发过内容。消息记录跟着本机节点走：节点不持久化历史，重启之后这里从空开始。三态状态机会在第一条消息创建后开始推进。"
    />
    <MessageBubble v-for="message in messages" :key="message.id" :message="message" />
  </div>
</template>
