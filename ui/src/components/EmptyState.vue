<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
defineProps<{ title: string; hint: string }>();
</script>

<template>
  <div class="empty">
    <div class="empty__glyph" aria-hidden="true"></div>
    <p class="empty__title">{{ title }}</p>
    <p class="empty__hint">{{ hint }}</p>
    <slot />
  </div>
</template>
