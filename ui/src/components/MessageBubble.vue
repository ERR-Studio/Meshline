<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { Message } from '../api/types';
import { formatClock } from '../domain/labels';
import MessageStateBadge from './MessageStateBadge.vue';

defineProps<{ message: Message }>();
</script>

<template>
  <article class="msg" :class="{ 'msg--self': message.fromSelf }">
    <div class="bubble">{{ message.body }}</div>
    <div class="msg__meta">
      <span>{{ message.senderLabel }}</span>
      <span>{{ formatClock(message.sentAtMs) }}</span>
      <MessageStateBadge :state="message.state" />
    </div>
  </article>
</template>
