<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed, onMounted } from 'vue';

import FailureBanner from '../components/FailureBanner.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { ROLE_HINT, ROLE_LABEL, roleSummary } from '../domain/labels';
import { loadBalance, session } from '../state/session';

const startup = computed(() => session.startup);
const role = computed(() => startup.value?.role ?? null);

onMounted(() => {
  void loadBalance();
});
</script>

<template>
  <PaneHeader title="设置" subtitle="角色只由配置文件决定，没有命令行开关（C-ROLE-3）" />
  <div class="scroll">
    <div class="card">
      <h3>角色</h3>
      <p class="empty__hint">
        同一份二进制具备全部能力；角色只决定启用哪些职责。这份界面不会自行推断角色，只显示外壳读到的值。
      </p>
      <dl class="kv">
        <dt>节点状态</dt>
        <dd>
          {{ startup?.node.running ? '正在服务' : '没有启动' }}
        </dd>
        <dt>本端身份</dt>
        <dd class="mono">{{ startup?.node.identity ?? '—' }}</dd>
        <dt>通道标识</dt>
        <dd class="mono">{{ startup?.node.nodeId ?? '—' }}</dd>
        <dt>当前角色</dt>
        <dd>{{ role ? roleSummary(role.roles) : '—' }}</dd>
        <dt>来源</dt>
        <dd class="mono">{{ role?.source }}</dd>
        <dt>来源方式</dt>
        <dd>{{ role?.origin === 'file' ? '配置文件' : '普通用户设备的默认值' }}</dd>
        <dt>配置名</dt>
        <dd>{{ role?.profileName ?? '未命名' }}</dd>
        <dt>公网地址</dt>
        <dd class="mono">{{ role?.publicAddress ?? '未配置（客户端角色）' }}</dd>
        <dt>编译进来的能力</dt>
        <dd>{{ startup?.capabilities.length ?? 0 }} 项：{{ startup?.capabilities.join('、') }}</dd>
      </dl>
      <ul class="role-list">
        <li v-for="name in role?.roles ?? []" :key="name" class="chip" :title="ROLE_HINT[name]">
          {{ ROLE_LABEL[name] }}
        </li>
      </ul>
    </div>

    <div class="card">
      <h3>Coin 余额</h3>
      <p v-if="session.balance" class="value mono">
        {{ session.balance.amount }} {{ session.balance.unit }}
      </p>
      <p v-else class="empty__hint">
        余额是链上事实，只有激励链能给。现在这条路上顶着一个有名字的替身实现（见下方「仍由替身顶着的部分」），
        它不返回任何数字——编一个 0 会被读成「余额是零」。
      </p>
      <FailureBanner :failure="session.balanceFailure" title="读不到余额" />
    </div>

    <div class="card">
      <h3>仍由替身顶着的部分</h3>
      <ul v-if="(startup?.standIns.length ?? 0) > 0" class="role-list">
        <li v-for="name in startup?.standIns ?? []" :key="name" class="chip mono">{{ name }}</li>
      </ul>
      <p v-else class="empty__hint">没有：这条路径上全部由真实节点给出。</p>
      <p class="empty__hint">
        会话与消息来自本机节点，节点自己负责端侧加解密与投递。这些名字就是界面要显示的名字，不另起别名。
      </p>
    </div>

    <div class="card">
      <h3>版本</h3>
      <dl class="kv">
        <dt>节点版本</dt>
        <dd class="mono">{{ startup?.nodeVersion }}</dd>
        <dt>数据来源</dt>
        <dd class="mono">{{ startup?.provenance }}</dd>
      </dl>
    </div>
  </div>
</template>
