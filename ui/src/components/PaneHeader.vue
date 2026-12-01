<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { ConversationKind } from '../api/types';
import { CONVERSATION_KIND_LABEL } from '../domain/labels';

defineProps<{ title: string; subtitle: string; kind?: ConversationKind }>();
</script>

<template>
  <header class="pane-header">
    <div>
      <div class="pane-header__title">{{ title }}</div>
      <div class="pane-header__sub">{{ subtitle }}</div>
    </div>
    <span v-if="kind" class="chip" :class="`chip--${kind}`">{{ CONVERSATION_KIND_LABEL[kind] }}</span>
    <slot />
  </header>
</template>
