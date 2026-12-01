<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<template>
  <div class="centered">
    <div class="card" style="max-width: 560px">
      <h3>界面没有运行在 Tauri 外壳里</h3>
      <p class="empty__hint">
        数据只能来自外壳里的 ClientApi。直接在浏览器打开时既没有角色配置也没有节点，所以这里不显示任何会话。
      </p>
      <pre class="mono">cd ui &amp;&amp; pnpm build
cd ../app &amp;&amp; pnpm tauri dev</pre>
      <p class="empty__hint">
        本地开发也可以只跑 <span class="mono">pnpm --dir app tauri dev</span>：它同时启动 Vite 与外壳。
      </p>
    </div>
  </div>
</template>
