<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed } from 'vue';

import AppSidebar from './components/AppSidebar.vue';
import EmptyState from './components/EmptyState.vue';
import StartupError from './components/StartupError.vue';
import UnlockScreen from './components/UnlockScreen.vue';
import ChannelView from './screens/ChannelView.vue';
import ContactAddView from './screens/ContactAddView.vue';
import DirectChatView from './screens/DirectChatView.vue';
import GroupView from './screens/GroupView.vue';
import SettingsView from './screens/SettingsView.vue';
import { session } from './state/session';
import { vault } from './state/vault';

const selected = computed(
  () => session.conversations.find((item) => item.id === session.selectedId) ?? null,
);
</script>

<template>
  <!-- 状态库锁着时先开门：这一屏之前不显示任何会话，密钥库那条路上它永远不会出现。 -->
  <div v-if="vault.lock" class="shell shell--single">
    <UnlockScreen :failure="vault.lock" />
  </div>
  <div v-else-if="session.startupFailure" class="shell shell--single">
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
      <!-- 推送被丢掉时如实说：本端记录可能缺消息，不能看起来完整。 -->
      <div v-if="session.gap !== null" class="banner banner--failure banner--inline" role="alert">
        <div>
          <strong>有 {{ session.gap }} 条推送被丢掉</strong>
          <span class="mono">本端记录可能不完整</span>
          <p class="empty__hint">
            链路拥塞时节点推给界面的消息被丢了，节点自己也去重了重发，所以这些消息不会自动补回来。
            这里显示的是本端确实收到的那一部分。
          </p>
        </div>
      </div>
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
