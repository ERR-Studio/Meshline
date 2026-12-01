<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { navigate, session } from '../state/session';
import ConversationList from './ConversationList.vue';
import ProvenanceNotice from './ProvenanceNotice.vue';
import RoleBadge from './RoleBadge.vue';

const inConversations = (): boolean =>
  session.screen === 'conversations' || session.screen === 'chat';
</script>

<template>
  <aside class="sidebar">
    <div class="brand">
      <strong>Meshline</strong>
      <span class="mono">{{ session.startup?.nodeVersion }}</span>
    </div>
    <nav class="nav">
      <button :aria-current="inConversations()" @click="navigate('conversations')">会话</button>
      <button :aria-current="session.screen === 'contacts'" @click="navigate('contacts')">
        加联系人
      </button>
      <button :aria-current="session.screen === 'settings'" @click="navigate('settings')">
        设置
      </button>
    </nav>
    <ConversationList v-if="inConversations()" />
    <div v-else class="conv-list"></div>
    <div class="sidebar__foot">
      <ProvenanceNotice />
      <RoleBadge />
    </div>
  </aside>
</template>
