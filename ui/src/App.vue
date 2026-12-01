<script setup lang="ts">
import { computed } from 'vue';

import AppSidebar from './components/AppSidebar.vue';
import EmptyState from './components/EmptyState.vue';
import StartupError from './components/StartupError.vue';
import ChannelView from './screens/ChannelView.vue';
import ContactAddView from './screens/ContactAddView.vue';
import DirectChatView from './screens/DirectChatView.vue';
import GroupView from './screens/GroupView.vue';
import SettingsView from './screens/SettingsView.vue';
import { session } from './state/session';

const selected = computed(
  () => session.conversations.find((item) => item.id === session.selectedId) ?? null,
);
</script>

<template>
  <div v-if="session.startupFailure" class="shell shell--single">
    <StartupError title="角色配置读取失败" :failure="session.startupFailure" />
  </div>
  <div v-else-if="session.startup === null" class="shell shell--single">
    <div class="centered">
      <p class="loading">正在读取角色配置…</p>
    </div>
  </div>
  <div v-else class="shell">
    <AppSidebar />
    <main class="pane">
      <SettingsView v-if="session.screen === 'settings'" />
      <ContactAddView v-else-if="session.screen === 'contacts'" />
      <ChannelView
        v-else-if="selected && selected.kind === 'channel'"
        :key="selected.id"
        :conversation="selected"
      />
      <GroupView
        v-else-if="selected && selected.kind === 'group'"
        :key="selected.id"
        :conversation="selected"
      />
      <DirectChatView
        v-else-if="selected && selected.kind === 'direct'"
        :key="selected.id"
        :conversation="selected"
      />
      <EmptyState
        v-else
        title="选一个会话，或者先加联系人"
        hint="左侧列出三种会话：私聊、群组、Channel。它们共用同一套消息状态机，差别只在参与者与发送权限。"
      />
    </main>
  </div>
</template>
