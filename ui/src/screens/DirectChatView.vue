<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed } from 'vue';

import type { Conversation } from '../api/types';
import Composer from '../components/Composer.vue';
import FailureBanner from '../components/FailureBanner.vue';
import MessageList from '../components/MessageList.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { composerGrant } from '../domain/capability';
import { loadMore, sendMessage, session } from '../state/session';

const props = defineProps<{ conversation: Conversation }>();
const grant = computed(() => composerGrant(props.conversation));
</script>

<template>
  <PaneHeader
    :title="conversation.title"
    :subtitle="`对端身份 ${conversation.subtitle}`"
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
  <Composer
    v-if="grant !== null"
    :grant="grant"
    :draft-key="conversation.id"
    :deliver="(text: string) => sendMessage(conversation.id, text)"
  />
</template>
