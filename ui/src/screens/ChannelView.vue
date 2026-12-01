<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed } from 'vue';

import type { Conversation } from '../api/types';
import ChannelPublish from '../components/ChannelPublish.vue';
import FailureBanner from '../components/FailureBanner.vue';
import MessageList from '../components/MessageList.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { isOwner, loadMore, session } from '../state/session';

const props = defineProps<{ conversation: Conversation }>();

// Channel 视图刻意不引用 Composer，也不接受任何「本端可以发言」的输入：订阅者没有回复入口是规格
// 规则（C-CONV-3、C-MSG-6），而 Composer 只能由 composerGrant() 产出的凭据打开，Channel 产不出
// 该凭据。因此这里没有输入框可藏，也没有 CSS 需要去隐藏它。
//
// 所有者侧的发布框是另一条路径（PublishBar）：它只在 `selfRole === 'owner'` 时出现在组件树里，
// 走 ClientApi 的 publish，而不是会话的发送路径。订阅者拿到的还是同一条只读视图。
const owner = computed(() => isOwner(props.conversation) && !props.conversation.locked);
// 本端记得这个频道，但这次进程里没有它的钥匙：历史读得到，收发不了。界面要说清楚这一点，
// 而不是让会话从列表里消失——消失的会话等于不存在。
const locked = computed(() => props.conversation.locked);
</script>

<template>
  <PaneHeader
    :title="conversation.title"
    :subtitle="`${conversation.subtitle} · 只有所有者可以发布`"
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
  <FailureBanner :failure="session.sendFailures[conversation.id] ?? null" title="发布没有成功" />
  <div v-if="locked" class="channel-foot">
    <strong>这个频道的钥匙不在本端</strong>
    <p class="empty__hint">
      频道密钥不落盘，所以重启之后要重新拿到它：订阅者重新订阅一次，所有者用同一个频道名重新建一次
      （标识由「所有者 + 名字」派生，所以还是这一个频道、上面这些历史也还是同一条，只是钥匙换成了新的，
      订阅者需要再拿一次分发信封）。在那之前本端发布不了，也收不到新的发布。
    </p>
  </div>
  <ChannelPublish v-else-if="owner" :conversation-id="conversation.id" />
  <div v-else class="channel-foot">
    <strong>订阅者只能接收</strong>
    <p class="empty__hint">
      Channel 是单向广播会话，规格不设回复入口，也不做群组式的互回讨论。本视图的组件树里没有输入框组件，
      也不是用样式把它藏起来——订阅者侧连发布入口都没有，只有所有者才有。
    </p>
  </div>
</template>
