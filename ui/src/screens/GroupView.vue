<script setup lang="ts">
import { computed } from 'vue';

import type { Conversation } from '../api/types';
import Composer from '../components/Composer.vue';
import FailureBanner from '../components/FailureBanner.vue';
import MessageList from '../components/MessageList.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { composerGrant } from '../domain/capability';
import { sendMessage, session } from '../state/session';

const props = defineProps<{ conversation: Conversation }>();
const grant = computed(() => composerGrant(props.conversation));
</script>

<template>
  <PaneHeader
    :title="conversation.title"
    :subtitle="`${conversation.subtitle} · 成员都可以在群内发言`"
    :kind="conversation.kind"
  />
  <MessageList :messages="session.messages" :failure="session.messagesFailure" />
  <FailureBanner :failure="session.sendFailures[conversation.id] ?? null" title="发送没有成功" />
  <p class="note">
    增删成员与修改群名需要群主密钥授权（C-GRP-5），本期没有接线，所以这里没有管理入口。
  </p>
  <Composer
    v-if="grant !== null"
    :grant="grant"
    :draft-key="conversation.id"
    :deliver="(text: string) => sendMessage(conversation.id, text)"
  />
</template>
