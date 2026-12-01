<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { Conversation } from '../api/types';
import { CONVERSATION_KIND_LABEL, formatClock } from '../domain/labels';

defineProps<{ conversation: Conversation; selected: boolean }>();
const emit = defineEmits<{ open: [] }>();

function initial(title: string): string {
  return [...title].slice(0, 1).join('').toUpperCase();
}
</script>

<template>
  <button class="conv-row" :aria-current="selected" @click="emit('open')">
    <span class="avatar" :class="`avatar--${conversation.kind}`" aria-hidden="true">
      {{ initial(conversation.title) }}
    </span>
    <span style="min-width: 0">
      <span class="conv-row__title">{{ conversation.title }}</span>
      <span class="conv-row__sub">{{ conversation.subtitle }}</span>
    </span>
    <span class="conv-row__time">
      <span class="chip" :class="`chip--${conversation.kind}`">{{ CONVERSATION_KIND_LABEL[conversation.kind] }}</span>
      <span v-if="conversation.lastMessageAtMs !== null">
        {{ formatClock(conversation.lastMessageAtMs) }}
      </span>
    </span>
  </button>
</template>
