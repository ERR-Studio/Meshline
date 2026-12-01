<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 转为公开仓库：操作清单

这份清单写给仓库所有者（raiot）。它对应 MESH-23 的发布前审计；审计结论见 `reports/MESH-23.md`
（Captain drive）。

## 状态：翻已经发生了

审计时（2026-12-01T16:35Z）复核了 GitHub API：**`err-studio/meshline` 已经是公开仓库**
（`GET /repos/ERR-Studio/Meshline` 不带凭据即可读到，`private: false`，`created_at` 是
2026-12-01T06:23Z）。也就是说这份清单写于「翻之前、翻之后」这件事已经不清楚的时候：

- §0 与 §1 记录的是**翻之前应当确认什么**、以及翻的确切路径。它们现在是记录，不是待办。
- §2、§3、§4、§5 是**现在**要做的：三把免费的锁、四条事后验证、以及那条硬规则。

好消息是审计本身没有变：历史里没有真实密钥、没有凭据、没有开发机路径（见报告），所以这次「事后
才知道」没有代价。但下一台要公开的仓库请按 §0 → §1 的顺序走。

**公开是不可逆的。** 仓库一旦公开：GitHub 立刻建立 fork 网络，任何一个 fork 都保留完整历史；
第三方镜像（GH Archive、各类代码搜索引擎）会在几分钟内抓走全部提交。删库、改历史、事后撤回都
不能把已经出去的内容收回来。所以下面的顺序是「先确认干净，再翻可见性」，不是反过来。

## 现状复核（2026-12-02）

| 项目 | 状态 | 证据 |
| --- | --- | --- |
| 仓库可见性 | **已经是 public** | 无凭据 `GET /repos/ERR-Studio/Meshline` → `private: false` |
| 已有 fork | 0 | `forks_count: 0` |
| 历史里的真实密钥 | 无 | gitleaks `--all` 0 hit；手工 grep 全历史 0 hit |
| Private vulnerability reporting | **关闭** | `GET /repos/.../private-vulnerability-reporting` → `{"enabled": false}` |
| Secret scanning / push protection | 未复核 | 需要 admin 权限，当前凭据 403 |
| 分支保护 / ruleset | 未复核 | 同上 |
| self-hosted runner | 未复核 | 同上；Settings → Actions → Runners 里应当为空 |

## 0. 翻之前必须确认的事

- [ ] **审计结论是「可以翻」**：`reports/MESH-23.md` 顶部的裁决。历史里没有真实密钥、没有凭据、
      没有开发机路径。
- [ ] **`meshline-genesis.keys` 不在仓库里，也不在仓库所在目录的任何位置。**
      这份文件是网络的根信任（`docs/genesis-ceremony.md`），内容是 TOML 里的七段十六进制种子。
      **GitHub 的 secret scanning 与 push protection 认不出它**：那两套规则靠已知令牌前缀与 PEM 头匹配，
      一段裸十六进制不会命中。也就是说这道闸门对最要命的那份材料是不存在的，只能靠「它根本不在
      git 工作树里」这一条事实。`--secret` 请写到仓库之外（例如 `~/meshline-genesis-<日期>.keys`）。
      `.gitignore` 里的 `*.keys` 只是兜底，不是保障。
- [ ] **工作树干净**：`git status` 没有待提交的配置、日志、`.env`、keystore。
- [ ] **CI 在 `main` 上是绿的**，否则公开第一天就挂着红灯。
- [ ] **没有 self-hosted runner 挂在这个仓库上**：Settings → Actions → Runners 里除了 GitHub-hosted
      之外应当为空。公开之后 fork 的 PR 会执行任意代码，详见 §5。

## 1. 翻可见性（如仍为 private）

需要仓库 admin 权限。本节记录的是确切路径，供下一次复用。

1. 打开仓库页 → **Settings**
2. 左侧 **General**，滚到底部的 **Danger Zone**
3. 点 **Change repository visibility** → **Change to public**
4. 弹窗要求输入仓库全名 `err-studio/meshline` 确认，并提示 fork 与镜像的后果
5. 确认

侧栏的 **Insights → Traffic**、**Security** 标签会在这一分钟里出现——它们只对公开仓库可见，
是翻成功的直接证据。

## 2. 翻完立刻打开三把免费的锁

公开仓库自带这些能力，但**不会全都自动打开**。路径都在 **Settings → Code security**
（旧界面上叫 Code security and analysis）：

| 项目 | 公开仓库的费用 | 默认状态 | 要做什么 |
| --- | --- | --- | --- |
| Dependency graph / Dependabot alerts | 免费 | 公开仓库默认开启 | 检查是 **Enabled**；不是就点 Enable |
| Dependabot security updates | 免费 | **关闭** | 建议开启：它会自动开升级 PR |
| Secret scanning alerts | 免费 | 公开仓库默认开启 | 检查是 **Enabled**；确认告警会推给 owner |
| **Push protection** | 免费 | **关闭** | **务必手动开启**——它才是拦住真钥匙的那一道 |
| Private vulnerability reporting | 免费 | **关闭** | 开启：`SECURITY.md` 让报告者走 Security 标签，那个按钮必须真的存在 |

Push protection 值得单独说一句：它在你 `git push` 的那一刻扫描新增内容，发现可识别的令牌就直接
拒绝推送，而不是事后告警。告警意味着密钥已经落在公开历史上，只能轮换；push protection 意味着它
根本没有进过仓库。代价是偶尔会挡住测试夹具里的假令牌，那种情况在弹窗里点「allow」并写明理由。

它挡不住的东西要记住：**自己生成的十六进制种子、口令、私钥的裸字节**。GitHub 只认它有模式的
那几百种令牌。所以 §0 的那条才是硬约束。

## 3. 翻完要验证的四件事

- [ ] **工作流照常运行**：往 `main` 推一个空提交，或看 Actions 里最近一次 `push` 触发的 run。
      从私有切公开时工作流**不会**被禁用，但值得看一眼 `ci` 与 `client` 两个 workflow 都还是
      **active**（Settings → Actions → General）。
- [ ] **Action 权限没变宽**：两个 workflow 都声明了 `permissions: contents: read`，保持如此。
      公开之后 fork PR 拿到的 `GITHUB_TOKEN` 是只读的，这一条让 fork 的 PR 无法用我们的 token 回写。
- [ ] **分支保护 / ruleset 仍然生效**：Settings → Rules（或 Branches）。确认 `main` 上仍然要求
      PR、要求 review、要求必需检查通过。私有仓库的 ruleset 在切公开时会被保留，但这一条值得亲眼看
      一次——它是唯一挡住「有人直接推 `main`」的东西。
- [ ] **fork 的 PR 需要人工批准才跑工作流**：GitHub 对首次贡献者的 workflow 默认要求审批，
      保持默认，不要为了「CI 快一点」把它关掉。

## 4. 公开之后仍然成立的老规矩

- 秘密不进仓库（`docs/PROJECT-CONSTRAINTS.md` B5）。push protection 是辅助，不是替代。
- 提交历史里的作者身份是公开的：本仓库的提交署名是 `raiots` 的 GitHub 账号，这是预期行为。
- 发现已在公开历史里的真实凭据时的顺序是：**先轮换，再清理**。凭据轮换是廉价且永远正确的；
  改写历史不是——fork 与镜像已经拿走了旧的那份。

## 5. 硬规则：公开之后不挂 self-hosted runner

**公开仓库不得挂任何 self-hosted runner。**

原因不是「可能出问题」，而是必然出问题：公开仓库允许任何人开 fork PR，而 PR 的 workflow 会在这个
runner 上执行**对方写的代码**。GitHub 对首次贡献者要求审批，但审批是给人看的，不是安全边界——一次
点错的 Approve 就等于把 attacker 的进程放进了一台你能访问内网的机器：它在那里读环境变量、读
`~/.ssh`、读其他仓库的 checkout、向内网发起连接。仓库的只读 token 限制不了这些，因为威胁不在
GitHub 的权限模型里，而在 runner 所在的网络上。

需要 self-hosted 能力的活（更快的 CPU、缓存、macOS 打包）应当放在**私有**仓库里跑，或者用
GitHub-hosted 的大规格 runner。这条规则在 `docs/PROJECT-CONSTRAINTS.md` B15 里也写了一份。

## 6. 这一次不做的收尾（记录在案）

- **Action 目前按标签固定**（`actions/checkout@v4` 这类），不按提交 SHA。公开之后建议改成 SHA，
  因为它们决定了在 runner 上执行什么代码；这属于供应链加固，不阻塞发布。
- **刷子式的依赖安全升级**由 Dependabot 接管；`cargo deny check` 仍然是合并门禁（B10）。
