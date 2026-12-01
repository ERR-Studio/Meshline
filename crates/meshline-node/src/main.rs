//! 所有角色运行的唯一二进制（规格「统一二进制与角色配置」）。
//!
//! ```
//! meshline --config <file>             # 按配置文件启动，角色全部来自文件
//! meshline check-config --config <file>
//! meshline init-keystore --config <file>
//! meshline genesis --public <path> --secret <path> --entry <node-id>@<multiaddr> ...
//! ```
//!
//! 没有 `--role`：角色是配置，不是命令行开关（`C-ROLE-1`、ADR-0013 §1）。启动后打印启用的
//! 角色，然后服务，收到 SIGINT 时把手上的工作做完再退出。

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use meshline_node::{Node, NodeConfig};

const USAGE: &str = "usage: meshline [--config <path>] | check-config --config <path> | init-keystore --config <path> | genesis --public <path> --secret <path> --entry <node-id>@<multiaddr> [--entry ...] [--force]";

fn main() -> ExitCode {
    match dispatch(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: Vec<String>) -> Result<(), String> {
    // `genesis` 自带参数，不需要配置：它跑在一次性的仪式机上，不是一台正在服务的节点。
    if args.first().map(String::as_str) == Some("genesis") {
        return genesis(&args[1..]);
    }
    let mut command = "run".to_owned();
    let mut config: Option<PathBuf> = None;
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--config" => {
                let path = rest
                    .next()
                    .ok_or_else(|| format!("--config needs a path\n{USAGE}"))?;
                config = Some(PathBuf::from(path));
            }
            "--role" => {
                return Err("roles come from the config file only (ADR-0013); \
                            use --config <path>"
                    .to_owned());
            }
            "--help" | "-h" => return Ok(()),
            other if other.starts_with('-') => {
                return Err(format!("unknown option {other}\n{USAGE}"));
            }
            "run" | "check-config" | "init-keystore" => command = arg,
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    let config = config.ok_or_else(|| format!("--config <path> is required\n{USAGE}"))?;
    match command.as_str() {
        "check-config" => check_config(&config),
        "init-keystore" => init_keystore(&config),
        _ => run(&config),
    }
}

/// 跑一次创世仪式：写公开构件与 0600 的私钥文件，并把两份路径与告警打出来。
fn genesis(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", meshline_node::ceremony::USAGE);
        return Ok(());
    }
    let request = meshline_node::ceremony::cli::request(args)?;
    let created = meshline_node::ceremony::create(&request).map_err(|error| error.to_string())?;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "public artifact: {}", created.public.display());
    let _ = writeln!(out, "genesis keys:");
    for key in &created.genesis_keys {
        let _ = writeln!(out, "  {key}");
    }
    let _ = writeln!(out, "secret file: {} (mode 0600)", created.secret.display());
    let _ = writeln!(out, "warning: {}", meshline_node::ceremony::SECRET_WARNING);
    Ok(())
}

fn check_config(path: &std::path::Path) -> Result<(), String> {
    let config = NodeConfig::load(path).map_err(|error| error.to_string())?;
    // 创世材料也在这里验：`NodeConfig::load` 只读配置，不会打开 `[network].genesis`，所以一份缺签名
    // 或写错的构件在只验配置的流程里是「通过」的——那正是运营者最容易被骗过的一步。
    let chain = meshline_node::node::genesis::checked(
        config.network.genesis.as_deref(),
        meshline_node::node::now_ms() / 1000,
    )
    .map_err(|error| error.to_string())?;
    let roles = config
        .role_names()
        .iter()
        .map(|role| format!("{role:?}").to_lowercase())
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = std::io::stdout().lock();
    let _ = writeln!(
        out,
        "config ok: {} roles [{roles}] genesis v{} with {} entries",
        path.display(),
        chain.latest().version(),
        chain.entries(meshline_node::node::now_ms() / 1000).len()
    );
    Ok(())
}

fn init_keystore(path: &std::path::Path) -> Result<(), String> {
    let config = NodeConfig::load(path).map_err(|error| error.to_string())?;
    let key_path = config
        .node
        .key_path()
        .ok_or_else(|| "the config names no keystore path".to_owned())?;
    let label = config
        .profile_name
        .clone()
        .unwrap_or_else(|| "primary".to_owned());
    // 设备密钥先就位：密钥文件本身要它才写得成密文。没有 OS 密钥库时这里会问一次口令。
    let dir = config
        .node
        .vault_dir()
        .ok_or_else(|| "the config names no state directory".to_owned())?;
    let vault = meshline_node::vault::Vault::unlock(&dir).map_err(|error| error.to_string())?;
    let keystore = meshline_node::keystore::Keystore::create(
        &vault,
        &key_path,
        &label,
        meshline_node::node::now_ms(),
    )
    .map_err(|error| error.to_string())?;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(
        out,
        "keystore written: {} (identity {})",
        keystore.path().display(),
        keystore.identity().fingerprint()
    );
    Ok(())
}

fn run(path: &std::path::Path) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))?;
    runtime.block_on(async {
        let node = Node::start(path).await.map_err(|error| error.to_string())?;
        let roles = node
            .role_names()
            .iter()
            .map(|role| format!("{role:?}").to_lowercase())
            .collect::<Vec<_>>()
            .join(", ");
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "meshline-node {}", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(out, "roles: {roles}");
        let _ = writeln!(out, "node: {}", node.node_id());
        let _ = writeln!(out, "serving");
        drop(out);

        let _ = tokio::signal::ctrl_c().await;
        node.shutdown().await.map_err(|error| error.to_string())?;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "stopped");
        Ok(())
    })
}
