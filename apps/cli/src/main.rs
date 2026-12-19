use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ivm_core::{IvmError, IvmResult};
use ivm_device_manager::DeviceManager;
use base64::Engine;
use serde_json::{json, Value};

#[derive(Parser, Debug)]
#[command(name = "ivm-cli", version, about = "iVM virtual device manager command line interface")]
struct Cli {
    /// Override the iVM data directory.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Devices {
        #[command(subcommand)]
        command: DeviceCommands,
    },
    Apps {
        #[command(subcommand)]
        command: AppCommands,
    },
    Screenshot {
        id: String,
        output: PathBuf,
    },
    Runtimes {
        #[command(subcommand)]
        command: RuntimeCommands,
    },
    Snapshots {
        #[command(subcommand)]
        command: SnapshotCommands,
    },
    Doctor,
    Version,
}

#[derive(Subcommand, Debug)]
enum DeviceCommands {
    List,
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        model: String,
        #[arg(long)]
        os: String,
        #[arg(long)]
        runtime: String,
    },
    Start {
        id: String,
    },
    Stop {
        id: String,
    },
    Restart {
        id: String,
    },
    Delete {
        id: String,
        #[arg(long)]
        purge: bool,
    },
    ExportConfig {
        id: String,
        output: PathBuf,
    },
    ImportConfig {
        input: PathBuf,
    },
    OpenFolder {
        id: String,
    },
}

#[derive(Subcommand, Debug)]
enum AppCommands {
    Inspect {
        path: PathBuf,
    },
    Install {
        id: String,
        path: PathBuf,
    },
    List {
        id: String,
    },
    Launch {
        id: String,
        bundle_id: String,
    },
    Uninstall {
        id: String,
        bundle_id: String,
    },
}

#[derive(Subcommand, Debug)]
enum RuntimeCommands {
    List,
    Connect {
        #[arg(long)]
        url: String,
        #[arg(long)]
        pairing_code: Option<String>,
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        client_name: Option<String>,
    },
    Disconnect {
        #[arg(long)]
        revoke: bool,
    },
    Status,
}

#[derive(Subcommand, Debug)]
enum SnapshotCommands {
    List {
        #[arg(long)]
        device: Option<String>,
    },
    Create {
        #[arg(long)]
        device: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        description: String,
    },
    Restore {
        id: String,
    },
    Delete {
        id: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let manager = match DeviceManager::new(cli.data_dir.clone()) {
        Ok(manager) => manager,
        Err(error) => {
            report_error(&cli, error);
            return ExitCode::from(1);
        }
    };
    let result = run(cli.json, cli.command, &manager);
    match result {
        Ok(value) => {
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()));
            } else if !value.is_null() {
                println!("{}", render_text(&value));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            report_error(&Cli {
                data_dir: None,
                json: cli.json,
                command: Commands::Doctor,
            }, error);
            ExitCode::from(1)
        }
    }
}

fn report_error(cli: &Cli, error: IvmError) {
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"ok": false, "error": error})).unwrap()
        );
    } else {
        eprintln!("error: {error}");
    }
    std::process::exit(error.exit_code() as i32);
}

fn run(json: bool, command: Commands, manager: &DeviceManager) -> IvmResult<Value> {
    let _ = json;
    match command {
        Commands::Devices { command } => match command {
            DeviceCommands::List => {
                let devices = manager.list_devices()?;
                Ok(serde_json::to_value(devices)?)
            }
            DeviceCommands::Create { name, model, os, runtime } => {
                let runtime: ivm_core::RuntimeKind = runtime.parse().map_err(|e| IvmError::InvalidConfiguration(e))?;
                let device = manager.create_device(ivm_device_manager::CreateDeviceRequest {
                    name,
                    model_id: model,
                    os_version_id: os,
                    runtime,
                    hardware: None,
                })?;
                Ok(serde_json::to_value(device)?)
            }
            DeviceCommands::Start { id } => {
                let device = manager.start_device(&id)?;
                Ok(serde_json::to_value(device)?)
            }
            DeviceCommands::Stop { id } => {
                let device = manager.stop_device(&id)?;
                Ok(serde_json::to_value(device)?)
            }
            DeviceCommands::Restart { id } => {
                let device = manager.restart_device(&id)?;
                Ok(serde_json::to_value(device)?)
            }
            DeviceCommands::Delete { id, purge } => {
                manager.delete_device(&id, purge)?;
                Ok(json!({"deleted": id, "purged": purge}))
            }
            DeviceCommands::ExportConfig { id, output } => {
                let path = manager.export_device_config(&id, &output)?;
                Ok(json!({"path": path}))
            }
            DeviceCommands::ImportConfig { input } => {
                let device = manager.import_device_config(&input)?;
                Ok(serde_json::to_value(device)?)
            }
            DeviceCommands::OpenFolder { id } => {
                let path = manager.open_device_folder(&id)?;
                Ok(json!({"path": path}))
            }
        },
        Commands::Apps { command } => match command {
            AppCommands::Inspect { path } => {
                let result = manager.inspect_package(&path)?;
                Ok(serde_json::to_value(result)?)
            }
            AppCommands::Install { id, path } => {
                let result = manager.install_package(&id, &path)?;
                Ok(serde_json::to_value(result)?)
            }
            AppCommands::List { id } => {
                let apps = manager.list_apps(&id)?;
                Ok(serde_json::to_value(apps)?)
            }
            AppCommands::Launch { id, bundle_id } => {
                manager.launch_app(&id, &bundle_id)?;
                Ok(json!({"launched": bundle_id}))
            }
            AppCommands::Uninstall { id, bundle_id } => {
                manager.uninstall_app(&id, &bundle_id)?;
                Ok(json!({"uninstalled": bundle_id}))
            }
        },
        Commands::Screenshot { id, output } => {
            let result = manager.screenshot(&id, true)?;
            if let Some(path) = result.path {
                // Ensure the requested output path receives the file.
                std::fs::copy(&path, &output)?;
            } else {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&result.png_base64)
                    .map_err(|e| IvmError::InvalidConfiguration(format!("invalid screenshot: {e}")))?;
                std::fs::write(&output, bytes)?;
            }
            Ok(json!({"output": output, "captured_at": result.captured_at}))
        },
        Commands::Runtimes { command } => match command {
            RuntimeCommands::List => {
                let views = manager.runtime_views();
                Ok(serde_json::to_value(views)?)
            }
            RuntimeCommands::Connect { url, pairing_code, token, client_name } => {
                let status = manager.connect_remote(&url, pairing_code.as_deref(), token.as_deref(), client_name.as_deref())?;
                Ok(serde_json::to_value(status)?)
            }
            RuntimeCommands::Disconnect { revoke } => {
                let status = manager.disconnect_remote(revoke)?;
                Ok(serde_json::to_value(status)?)
            }
            RuntimeCommands::Status => {
                let status = manager.connection_status();
                Ok(serde_json::to_value(status)?)
            }
        },
        Commands::Snapshots { command } => match command {
            SnapshotCommands::List { device } => {
                let snapshots = manager.list_snapshots(device.as_deref())?;
                Ok(serde_json::to_value(snapshots)?)
            }
            SnapshotCommands::Create { device, name, description } => {
                let snapshot = manager.create_data_snapshot(&device, &name, &description)?;
                Ok(serde_json::to_value(snapshot)?)
            }
            SnapshotCommands::Restore { id } => {
                let device_id = manager.restore_snapshot(&id)?;
                Ok(json!({"restored": id, "device_id": device_id}))
            }
            SnapshotCommands::Delete { id } => {
                manager.delete_snapshot(&id)?;
                Ok(json!({"deleted": id}))
            }
        },
        Commands::Doctor => {
            let report = manager.run_diagnostics();
            Ok(serde_json::to_value(report)?)
        }
        Commands::Version => Ok(json!({
            "name": "iVM",
            "version": ivm_core::APP_VERSION,
            "data_dir": manager.data_dir(),
        })),
    }
}

fn render_text(value: &Value) -> String {
    if let Some(array) = value.as_array() {
        let mut out = String::new();
        for item in array {
            out.push_str(&serde_json::to_string_pretty(item).unwrap_or_default());
            out.push('\n');
        }
        return out.trim_end().to_string();
    }
    serde_json::to_string_pretty(value).unwrap_or_default()
}
