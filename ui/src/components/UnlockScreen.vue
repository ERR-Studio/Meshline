<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, nextTick, onMounted, ref, useTemplateRef } from 'vue';

import type { ClientApiFailure } from '../api/types';
import { unlockVault } from '../state/session';
import { vault } from '../state/vault';

const props = defineProps<{ failure: ClientApiFailure }>();

const passphrase = ref('');
const confirmation = ref('');
const mismatch = ref(false);
const busy = ref(false);
const attempts = ref(0);
const field = useTemplateRef<HTMLInputElement>('field');
/** 最近一次失败的原文。父组件把同一条放进 `vault.lock`，这里只是让它立刻出现在同一屏上。 */
const lastFailure = ref<ClientApiFailure | null>(null);

const shown = computed(() => lastFailure.value ?? props.failure);

/** 文件变了和口令错了是两件事：前者重输一百次也没用，所以那一支连输入框都不给。 */
const tampered = computed(() => shown.value.kind === 'vault-tampered');

/** 这一屏建库还是验库：建库时口令是设出来的，要输两遍；验库时只输一遍。 */
const setup = computed(() => vault.setup);

const title = computed(() => {
  if (tampered.value) {
    return '本端状态文件变了';
  }
  if (setup.value) {
    return '先给这份状态库设一句口令';
  }
  return shown.value.kind === 'vault-locked' ? '本端状态库锁着' : '解锁没有完成';
});

// 这一屏只有一件事可做，打开就把光标放进口令框里。
onMounted(() => field.value?.focus());

async function submit(): Promise<void> {
  if (busy.value || passphrase.value.length === 0) {
    return;
  }
  // 建库时口令会被直接采用：两次不一样就什么都不做，绝不拿第一次的输入去建库。
  if (setup.value && confirmation.value !== passphrase.value) {
    mismatch.value = true;
    return;
  }
  mismatch.value = false;
  busy.value = true;
  try {
    const failure = await unlockVault(passphrase.value);
    if (failure !== null) {
      lastFailure.value = failure;
      attempts.value += 1;
    }
  } finally {
    // 口令只活到这一次调用：无论成败，字段立刻清空，界面里不留任何副本。
    passphrase.value = '';
    confirmation.value = '';
    busy.value = false;
    await nextTick();
    field.value?.focus();
  }
}
</script>

<template>
  <div class="centered">
    <div class="card" style="max-width: 600px">
      <h3>{{ title }}</h3>

      <template v-if="tampered">
        <p class="empty__hint">
          盘上的密文没能通过校验：文件被改过、被截断，或者不是这把钥匙写的。重输口令不会打开它——口令是对的，
          坏的是文件。这个问题重试解决不了。
        </p>
        <p class="mono empty__hint" role="alert">{{ shown.detail }}</p>
        <p class="empty__hint">
          先确认这个状态目录没有被别的程序、同步盘或备份工具改写过。要恢复只能从一份没被改过的备份开始；
          继续在这里敲口令只会一遍遍得到同一个结果。
        </p>
      </template>

      <template v-else>
        <p v-if="setup" class="empty__hint">
          这份目录还是加密之前的状态，还没有口令。这次输入的口令会直接成为它的口令：之后每次启动都用它，
          节点不会保存第二份。请分开记好——口令丢了，本机的消息历史、群、频道与联系人就不再打得开，
          没有找回的路。
        </p>
        <p v-else class="empty__hint">
          这台机器上没有可用的系统密钥库，本端状态（消息历史、群、频道、联系人与身份密钥）由一句口令封盘。
          口令只交给本地节点这一次：界面不保存它，也不写进任何文件或日志。
        </p>

        <form class="field" @submit.prevent="submit">
          <label for="vault-passphrase">口令</label>
          <input
            id="vault-passphrase"
            ref="field"
            v-model="passphrase"
            type="password"
            autocomplete="off"
            spellcheck="false"
            :disabled="busy"
          />
          <template v-if="setup">
            <label for="vault-confirmation">再输一次</label>
            <input
              id="vault-confirmation"
              v-model="confirmation"
              type="password"
              autocomplete="off"
              spellcheck="false"
              :disabled="busy"
            />
          </template>
          <button class="primary" type="submit" :disabled="busy || passphrase.length === 0">
            {{ busy ? '正在解锁…' : setup ? '设口令并解锁' : '解锁' }}
          </button>
        </form>

        <p v-if="mismatch" class="empty__hint" role="alert">
          两次输入不一样，先改到一致再继续。这一次没有交给节点，也就没有建库。
        </p>
        <p v-else-if="attempts === 0" class="mono empty__hint">{{ shown.detail }}</p>
        <p v-else class="empty__hint" role="alert">
          <strong>没能打开。</strong>
          <span>{{ shown.detail }}</span>
        </p>
        <p v-if="attempts > 0" class="empty__hint">
          这个窗口已经试了 {{ attempts }} 次。这里没有「错几次就锁死」的门槛，那种按时钟退场的限制只是摆设：
          挡住猜口令的是 Argon2id（19 MiB、t=2，每次尝试都要真算一遍），不是这个计数。
        </p>
      </template>
    </div>
  </div>
</template>
