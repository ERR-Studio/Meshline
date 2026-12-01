# 依赖决策记录（B10）

`docs/PROJECT-CONSTRAINTS.md` 的 `B10` 要求：新增依赖须经 `cargo deny` 通过，并附一句加入理由；
**密码学 crate 在加入前必须单独评审**。这个文件就是那份评审记录，一份依赖一条。没有列在这里的依赖
表示它随某个已记录的项一起进来（见「随附」一栏）。

复核方式：

```bash
cargo deny check                      # 许可证、来源、安全公告、重复版本
cargo tree -p <crate> -e features     # 启用了哪些 feature、带进了哪些子树
cargo tree -i <crate>                 # 谁依赖它
```

## meshline-node 的落盘加密：四个新依赖（ADR-0015，PR #32）

这一组依赖只为一件事服务：把本端状态（消息历史、群、频道、联系人、身份密钥）以设备密钥封盘，
设备密钥来自 OS 密钥库或用户口令。算法本身由 ADR-0006 定案；这一节评审的是**具体实现**。

`cargo deny check` 结果：`advisories ok, bans ok, licenses ok, sources ok`。四个 crate 都在
`deny.toml` 的允许许可证集合内（MIT / Apache-2.0），都来自 crates.io，没有 git 依赖。

### chacha20poly1305 0.10.1 — XChaCha20-Poly1305 的实现

- **理由**：ADR-0006 已选定 XChaCha20-Poly1305 作为对称加密算法，而这是 RustCrypto 的参考实现。
  `meshline-crypto` 已经在用同一个 crate、同一个版本（`crates/meshline-crypto/Cargo.toml`），本 crate
  引入它不增加新的密码学面，只是让节点能对**自己的文件**做同样的 AEAD。用 `default-features = false`
  关掉 `std` 与 `getrandom`：nonce 由本 crate 用 `getrandom::fill` 显式生成。
- **维护与审计状态**：RustCrypto 组织维护，随附于大量生产项目；**没有针对该 crate 的第三方审计报告**，
  也不声称有。使用面被限制在「本端文件的一段 AEAD」，不参与身份或会话密钥派生（那些在
  `meshline-crypto` 里，另有其评审）。
- **为什么不是别的**：`aes-gcm` 的 96 位 nonce 在「随机取 nonce」下会撞（生日界 2^32 条），而状态文件
  是反复重写的，所以需要 XChaCha 的 192 位 nonce；`ring` 不提供 XChaCha20-Poly1305 的公开接口。
- **随附**：`aead`、`chacha20`、`poly1305`、`zeroize`（均 RustCrypto，MIT/Apache-2.0）。

### argon2 0.5.3 — 口令派生（Argon2id）

- **理由**：设备密钥的兜底来源是用户口令，而口令是低熵输入，必须用刻意慢、刻意吃内存的 KDF。
  ADR-0015 固定 Argon2id / 19 MiB / t=2 / p=1，参数与盐一起写进 `vault.toml`。`argon2` 是
  RustCrypto `password-hashes` 下的实现，纯 Rust、`no_std` 可用、`unsafe_code = forbid` 下可编译。
- **维护与审计状态**：RustCrypto 维护，是 Rust 生态里口令哈希的主流实现；**没有针对该 crate 的第三方
  审计报告**，也不声称有。风险面被限制在「把口令变成 32 字节」，派生结果只用于本端文件，不用于签名。
- **为什么不是别的**：`hkdf`/`blake3` 都太快，离线爆破同样快——它们是密钥派生，不是口令 KDF；
  `scrypt` 的内存-时间权衡更弱且 Rust 侧实现更少；`bcrypt` 有 72 字节口令上限且参数不可调内存。
- **随附**：`password-hash`、`base64ct`、`blake2`（均 RustCrypto）。

### keyring 3.6.3 — OS 密钥库的三平台绑定

- **理由**：ADR-0015 规定设备密钥优先放操作系统密钥库：Linux Secret Service、macOS Keychain、
  Windows Credential Manager。`keyring` 是唯一一处把这三条平台绑定收在同一个安全 API 后面的 crate，
  自己不含密码学（Linux 侧除外，见下）。
- **启用的后端**：`apple-native`（`security-framework`）、`windows-native`（`windows-sys`）、
  `sync-secret-service`（`dbus-secret-service` + **`vendored`**，后者把 libdbus 从源码编进来，所以
  `gates` job 不需要 `libdbus-1-dev`；`crypto-rust` 让 Secret Service 会话的 DH/AES-CBC 用纯 Rust
  实现而不是 OpenSSL）。三个 feature 都只在对应平台上编译。
- **`Cargo.lock` 里有 `openssl`，但它不在构建图里。** `openssl`、`openssl-sys`、`openssl-macros`、
  `openssl-src` 这四个包是 `dbus-secret-service` 的**可选**依赖（`crypto-openssl` feature，外加
  `keyring` 的 `vendored` 里的 `openssl?/vendored` 边），而 Cargo 的锁文件按全部可选依赖求闭包，所以
  它们会出现在 `Cargo.lock` 里。启用的 feature 是 `crypto-rust` 而不是 `crypto-openssl`，于是：

  ```console
  $ cargo tree -p meshline-node -e normal | grep -ci openssl
  0
  $ cargo tree -i openssl
  warning: nothing to print.
  ```

  也就是说没有任何一行 Rust 代码链接 OpenSSL，`gates` 里也不需要 `libssl-dev`；`cargo deny` 对这四
  个包的许可证与来源照样通过了。这一条留在这里，是因为只看 `Cargo.lock` 的人会合理地以为这个项目
  引入了 OpenSSL。
- **维护与审计状态**：由 hwchen 维护，Linux 后端 `dbus-secret-service` 属 open-source-cooperative；
  **没有第三方审计报告**，不声称有。它做的事只有「存取一段字符串」，失败时会明确回退到口令
  （`VaultError::Keyring` / `KeyMissing` 两条可分辨的错误）。
- **为什么不是别的**：`keyring` 4.x 需要自带 store 注册与 `keyring-core`，对「只要三条平台绑定」这个
  需求是多余的迁移；直接用 `security-framework` + `windows-sys` + `secret-service` 三套 API 会把这
  三份平台代码抄进节点，且 `secret-service` 只有 async 接口，而解锁发生在启动的同步路径上。
- **随附**：`dbus-secret-service`、`libdbus-sys`、`dbus`（vendored libdbus 源码）、`secret-service`
  的传递面、`aes`/`cbc`/`sha2`/`hkdf`（Secret Service 的会话加密）、`security-framework`、`windows-sys`。

### rpassword 7.5.5 — 关回显地读一次口令

- **理由**：口令提示要在 Linux / macOS / Windows 上都关掉回显，而这需要 termios / console API。
  本工作区 `unsafe_code = forbid`，所以不能手写这些调用；`rpassword` 正是这层安全封装，不含密码学。
- **维护与审计状态**：由 Conrad Kleinespel 维护的成熟小 crate；不涉及密码学，没有审计的必要性。
- **为什么不是别的**：`dialoguer` / `inquire` 带整套 TUI 交互，本节点只需要读一行；`libc` 直接调
  termios 需要 `unsafe`（`B11` 禁止）。

## 评审结论

- 四个 crate 的许可证、来源与安全公告均通过 `cargo deny check`；启用的 feature 已逐条列在上面。
- **三个密码学 crate（`chacha20poly1305`、`argon2`、`keyring` 传递面里的 `aes`/`cbc`/`sha2`/`hkdf`）
  没有第三方审计报告**。这一条的处置是缩小暴露面而不是假装没有：它们只作用于**本端文件**，
  不参与端到端加密、身份签名或会话密钥派生——那部分由 `meshline-crypto` 的已评审实现负责。
- **落点说明**：AEAD 与 Argon2id 的薄封装目前在 `meshline-node`（`vault` 模块），因为 `meshline-crypto`
  不在本线程的改动范围内。格式与密钥派生已经写成可搬动的形状（`StateKey` + 用途名派生 + AAD），
  日后若把封装挪进 `meshline_crypto::at_rest`，盘上的字节不需要变。
