<script setup lang="ts">
import type { Conversation } from '../api/types';
import MessageList from '../components/MessageList.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { session } from '../state/session';

// Channel 视图刻意不引用 Composer，也不接受任何「本端可以发言」的输入：订阅者没有回复入口是规格
// 规则（C-CONV-3、C-MSG-6），而 Composer 只能由 composerGrant() 产出的凭据打开，Channel 产不出
// 该凭据。因此这里没有输入框可藏，也没有 CSS 需要去隐藏它。
defineProps<{ conversation: Conversation }>();
</script>

<template>
  <PaneHeader
    :title="conversation.title"
    :subtitle="`${conversation.subtitle} · 只有所有者可以发布`"
    :kind="conversation.kind"
  />
  <MessageList :messages="session.messages" :failure="session.messagesFailure" />
  <div class="channel-foot">
    <strong>订阅者只能接收</strong>
    <p class="empty__hint">
      Channel 是单向广播会话，规格不设回复入口，也不做群组式的互回讨论。本视图的组件树里没有输入框组件，
      不是用样式把它藏起来。所有者的发布入口等真实节点接线后再做。
    </p>
  </div>
</template>
