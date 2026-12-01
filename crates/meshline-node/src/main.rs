//! 所有角色运行的唯一二进制（规格「统一二进制与角色配置」）。
//!
//! ```
//! meshline --config <file>             # 按配置文件启动，角色全部来自文件
//! meshline check-config --config <file>
//! meshline init-keystore --config <file>
//! ```
//!
//! 没有 `--role`：角色是配置，不是命令行开关（`C-ROLE-1`、ADR-0013 §1）。启动后打印启用的
//! 角色，然后服务，收到 SIGINT 时把手上的工作做完再退出。

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use meshline_node::{Node, NodeConfig};

const USAGE: &str = "usage: meshline [--config <path>] | check-config --config <path> | init-keystore --config <path>";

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

fn check_config(path: &std::path::Path) -> Result<(), String> {
    let config = NodeConfig::load(path).map_err(|error| error.to_string())?;
    let roles = config
        .role_names()
        .iter()
        .map(|role| format!("{role:?}").to_lowercase())
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "config ok: {} roles [{roles}]", path.display());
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
    let keystore =
        meshline_node::keystore::Keystore::create(&key_path, &label, meshline_node::node::now_ms())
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
