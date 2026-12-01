<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, ref } from 'vue';

import type { Conversation } from '../api/types';
import Composer from '../components/Composer.vue';
import FailureBanner from '../components/FailureBanner.vue';
import GroupManage from '../components/GroupManage.vue';
import MessageList from '../components/MessageList.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { composerGrant } from '../domain/capability';
import {
  addGroupMember,
  isOwner,
  loadMore,
  removeGroupMember,
  renameGroup,
  sendMessage,
  session,
} from '../state/session';

const props = defineProps<{ conversation: Conversation }>();

const grant = computed(() => composerGrant(props.conversation));
// 管理控件只在群主那里出现：非群主的组件树里没有 GroupManage，也没有任何灰掉的按钮。
const owner = computed(() => isOwner(props.conversation));
const detail = computed(() => (session.detail?.id === props.conversation.id ? session.detail : null));
const members = computed(() => detail.value?.members ?? []);
const busy = computed(() => session.sending[props.conversation.id] === true);
const removing = ref<string | null>(null);

async function remove(member: string): Promise<void> {
  removing.value = member;
  await removeGroupMember(props.conversation.id, member);
  removing.value = null;
}
</script>

<template>
  <PaneHeader
    :title="conversation.title"
    :subtitle="`${conversation.subtitle} · 成员都可以在群内发言`"
    :kind="conversation.kind"
  />
  <MessageList
    :messages="session.messages"
    :failure="session.messagesFailure"
    :has-more="session.nextCursor !== null"
    :more-failure="session.moreFailure"
    :loading-more="session.loadingMore"
    @more="loadMore()"
  />
  <FailureBanner :failure="session.sendFailures[conversation.id] ?? null" title="发送没有成功" />
  <section class="card manage">
    <h3>成员 · {{ members.length }}</h3>
    <FailureBanner v-if="session.detailFailure" :failure="session.detailFailure" title="成员读取失败" />
    <ul class="members">
      <li v-for="member in members" :key="member.id">
        <span class="members__label">{{ member.label }}</span>
        <span class="mono members__id">{{ member.isSelf ? '本端' : `${member.id.slice(0, 12)}…` }}</span>
        <button
          v-if="owner && !member.isSelf"
          class="ghost"
          type="button"
          :disabled="removing !== null"
          @click="remove(member.id)"
        >
          移出
        </button>
      </li>
    </ul>
  </section>
  <GroupManage
    v-if="owner"
    :title="conversation.title"
    :subtitle="conversation.subtitle"
    :members="members"
    :failure="session.manageFailures[conversation.id] ?? null"
    :busy="busy"
    @rename="(name: string) => renameGroup(conversation.id, name)"
    @add="(id: string) => addGroupMember(conversation.id, id)"
  />
  <p v-else class="note">
    增删成员与修改群名需要群主密钥授权，本端不是群主：这里没有管理入口。
  </p>
  <Composer
    v-if="grant !== null"
    :grant="grant"
    :draft-key="conversation.id"
    :deliver="(text: string) => sendMessage(conversation.id, text)"
  />
</template>

<style scoped>
.members {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.members li {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
}

.members__label {
  flex: 1;
}

.members__id {
  color: var(--muted);
  font-size: 11.5px;
}
</style>
