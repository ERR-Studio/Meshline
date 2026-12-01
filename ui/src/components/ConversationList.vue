<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { openConversation, session } from '../state/session';
import ConversationRow from './ConversationRow.vue';
import EmptyState from './EmptyState.vue';
import FailureBanner from './FailureBanner.vue';
</script>

<template>
  <div v-if="session.conversationsFailure" class="conv-list">
    <FailureBanner :failure="session.conversationsFailure" title="会话列表读取失败" />
  </div>
  <div v-else-if="session.conversations.length === 0" class="conv-list">
    <EmptyState
      title="还没有任何会话"
      hint="联系人只保存在本端。与对方线下交换公钥之后，才会出现私聊会话；群组与 Channel 由对方加入时带出。"
    />
  </div>
  <div v-else class="conv-list">
    <ConversationRow
      v-for="conversation in session.conversations"
      :key="conversation.id"
      :conversation="conversation"
      :selected="conversation.id === session.selectedId"
      @open="openConversation(conversation.id)"
    />
  </div>
</template>
