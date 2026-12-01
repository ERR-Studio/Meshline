// SPDX-License-Identifier: GPL-3.0-or-later
//! ClientApi 的 TypeScript 侧类型，逐字对应 `app/src-tauri/src/client/api.rs` 的序列化形状。
//!
//! 改这里就要同步改那里：Rust 用 `camelCase` 序列化，字段名必须与本节一致。规格约束在这里
//! 落成类型，而不是注释：
//! - 会话类型只有三种（C-CONV-1），状态只有三种（C-SM-2），都没有第四种可选值。

/** 三种会话类型。规格不允许新增第四种（C-CONV-1）。 */
export type ConversationKind = 'direct' | 'group' | 'channel';

/** 三态消息状态机。没有「已读」这个值，类型层面就表达不出已读回执（C-SM-2、C-MSG-5）。 */
export type MessageState = 'localPendingChain' | 'onChainPendingDelivery' | 'delivered';

/** 节点角色。与 `meshline_node::Role` 一一对应（C-ROLE-3）。 */
export type Role = 'client' | 'relay' | 'storage' | 'bootstrap';

/** 本端身份在会话里的位置。Channel 订阅者不是成员（规格「会话类型」），因此单独取值。 */
export type SelfRole = 'owner' | 'member' | 'subscriber';

/**
 * 数据从哪来：真实节点、明确标注的替身实现，或者节点根本没起来。
 *
 * 没有第四种取值：不存在「样本数据配上一个看起来像实时」的状态。
 */
export type Provenance = 'node' | 'stand-in' | 'unavailable';

/** 角色快照。角色只可能来自配置文件或客户端默认值，没有「命令行开关」这个来源（C-ROLE-3）。 */
export interface RoleSnapshot {
  readonly roles: readonly Role[];
  /** 配置里声明的第一条公网地址（multiaddr）；客户端角色没有。 */
  readonly publicAddress: string | null;
  /** 配置里的人类可读标签，例如 `home-server`。 */
  readonly profileName: string | null;
  /** 角色取自哪个文件；默认角色时为平台默认路径。 */
  readonly source: string;
  /** `default` 表示文件不存在、按普通用户设备的默认角色启动。 */
  readonly origin: 'file' | 'default';
}

/** 节点的运行状态。没起来时 `failure` 就是界面要显示的原因。 */
export interface NodeStatus {
  readonly running: boolean;
  /** 起不来时的原因原文。 */
  readonly failure?: string;
  /**
   * 那条失败的类别。界面按类别分支，不解析上面的文案：`vault-locked` 要问一次口令，
   * `vault-tampered` 不是重输能解决的。
   */
  readonly failureKind?: ClientApiErrorKind;
  /**
   * 锁着，而且这份目录里还没有 `vault.toml`：这次输入的口令会**成为**它的口令，界面要让人确认一遍，
   * 而不是只输一次。
   */
  readonly vaultSetup?: boolean;
  /** 本端身份指纹（`MHL1-…`），供线下核对。 */
  readonly identity?: string;
  /** 本端的通道标识。 */
  readonly nodeId?: string;
}

/** 启动画面需要的一切。UI 显示的角色只能来自这里，不得自行推断。 */
export interface Startup {
  readonly role: RoleSnapshot;
  /** 编译进这份二进制的全部能力，与角色无关（C-ROLE-4）。 */
  readonly capabilities: readonly string[];
  readonly nodeVersion: string;
  readonly provenance: Provenance;
  /** 节点状态。 */
  readonly node: NodeStatus;
  /** 这条路径上仍然由替身顶着的部分，名字即界面要显示的名字（例如 IncentiveClientStandIn）。 */
  readonly standIns: readonly string[];
}

/** 会话列表中的一项。 */
export interface Conversation {
  readonly id: string;
  readonly kind: ConversationKind;
  readonly title: string;
  /** 副标题：私聊显示对端身份指纹，群组显示成员数，Channel 显示订阅者数。 */
  readonly subtitle: string;
  readonly selfRole: SelfRole;
  readonly lastMessageAtMs: number | null;
  /**
   * 本端这次进程里有没有操作它的钥匙。只有 Channel 会是 `true`：历史照常读得到，收发要重新订阅
   * （订阅者）或用同一个名字重新建一次（所有者）。界面据此显示状态，而不是把会话藏起来。
   */
  readonly locked: boolean;
}

/** 一条消息及其本地状态。 */
export interface Message {
  readonly id: string;
  readonly conversationId: string;
  readonly senderLabel: string;
  readonly sentAtMs: number;
  readonly state: MessageState;
  /** 是否由本端发出，决定气泡左右与角色。 */
  readonly fromSelf: boolean;
  readonly body: string;
  /**
   * 这条消息在本端历史日志里的序号。界面的排序键：翻页取回的旧消息与推送到达的新消息按同一个键
   * 排，列表才不会因为「先到的排在前面」被打乱。没有落盘的那一条为 `null`。
   */
  readonly seq: number | null;
}

/**
 * 一页历史。`next` 非空表示还有更晚的消息，把它当 `after` 传回来就是下一页。
 *
 * 游标是节点的日志序号：同一条消息的游标永远不变，新消息排在它后面，所以翻页不会重复也不会跳过。
 */
export interface MessagePage {
  readonly messages: readonly Message[];
  readonly next: number | null;
}

/** 会话成员：群成员，或自己建的频道的订阅者。 */
export interface Member {
  readonly id: string;
  readonly label: string;
  readonly isSelf: boolean;
}

/**
 * 一个会话的细节：成员、所有者与标题。
 *
 * `selfRole` 决定界面显示哪些管理控件：不是所有者时那些控件**不存在**（`v-if`），不是灰掉的。
 */
export interface ConversationDetail {
  readonly id: string;
  readonly kind: ConversationKind;
  readonly title: string;
  readonly selfRole: SelfRole;
  readonly owner: string | null;
  readonly members: readonly Member[];
}

/** 一条消息的状态推进。节点在接收方确认后推来，界面据此把徽标换成「已投递」。 */
export interface MessageStateEvent {
  readonly conversationId: string;
  readonly messageId: string;
  readonly state: MessageState;
}

/** 有推送在链路拥塞时被丢掉的通知。界面据此说明本端记录可能不完整。 */
export interface MessageGapEvent {
  readonly dropped: number;
}

/** Coin 余额。真实数值只有节点能给，替身实现不编造数字。 */
export interface CoinBalance {
  readonly amount: string;
  readonly unit: string;
}

/** 一次加好友交换。二维码与短码是规格仅有的两种方式（C-ID-2）。 */
export interface ContactExchange {
  readonly mode: 'qr' | 'short-code';
  readonly value: string;
}

/** 已保存的联系人。只存在于本端（C-ID-1）。 */
export interface Contact {
  readonly id: string;
  readonly label: string;
  readonly fingerprint: string;
}

/** 受检的错误类别。UI 按类别给出固定文案，不解析后端字符串。 */
export type ClientApiErrorKind =
  | 'node-not-wired'
  | 'node-unavailable'
  | 'vault-locked'
  | 'vault-tampered'
  | 'stand-in'
  | 'shell-unavailable'
  | 'not-found'
  | 'config-invalid'
  | 'invalid-request'
  | 'internal';

/** ClientApi 的失败值。`node-not-wired` 表示这件事需要真实节点，替身实现不假装成功。 */
export interface ClientApiFailure {
  readonly kind: ClientApiErrorKind;
  /** 被拒绝的操作名，例如 `sendMessage`。 */
  readonly operation: string;
  readonly detail: string;
  /** 顶着这条路径的替身实现的名字（只有 `stand-in` 类别带它）。 */
  readonly standIn?: string;
}
