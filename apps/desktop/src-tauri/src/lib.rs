use std::sync::Mutex;

use ivm_core::{IvmError, RuntimeKind};
use ivm_device_manager::{CreateDeviceRequest, DeviceManager};
use serde::Deserialize;
use tauri::State;

pub struct AppState {
    pub manager: Mutex<DeviceManager>,
}

#[derive(Deserialize)]
pub struct CreateDevicePayload {
    pub name: String,
    pub model_id: String,
    pub os_version_id: String,
    pub runtime: RuntimeKind,
}

#[tauri::command]
fn list_devices(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.list_devices()?)?)
}

#[tauri::command]
fn create_device(state: State<AppState>, request: CreateDevicePayload) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    let device = manager.create_device(CreateDeviceRequest {
        name: request.name,
        model_id: request.model_id,
        os_version_id: request.os_version_id,
        runtime: request.runtime,
        hardware: None,
    })?;
    Ok(serde_json::to_value(device)?)
}

#[tauri::command]
fn start_device(state: State<AppState>, id: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.start_device(&id)?)?)
}

#[tauri::command]
fn stop_device(state: State<AppState>, id: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.stop_device(&id)?)?)
}

#[tauri::command]
fn restart_device(state: State<AppState>, id: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.restart_device(&id)?)?)
}

#[tauri::command]
fn delete_device(state: State<AppState>, id: String, purge: bool) -> Result<(), IvmError> {
    let manager = state.manager.lock().unwrap();
    manager.delete_device(&id, purge)
}

#[tauri::command]
fn export_device_config(state: State<AppState>, id: String, output: String) -> Result<String, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(manager.export_device_config(&id, std::path::Path::new(&output))?)
}

#[tauri::command]
fn import_device_config(state: State<AppState>, input: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.import_device_config(std::path::Path::new(&input))?)?)
}

#[tauri::command]
fn open_device_folder(state: State<AppState>, id: String) -> Result<String, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(manager.open_device_folder(&id)?)
}

#[tauri::command]
fn inspect_package(state: State<AppState>, path: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.inspect_package(std::path::Path::new(&path))?)?)
}

#[tauri::command]
fn install_package(state: State<AppState>, id: String, path: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.install_package(&id, std::path::Path::new(&path))?)?)
}

#[tauri::command]
fn list_apps(state: State<AppState>, id: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.list_apps(&id)?)?)
}

#[tauri::command]
fn launch_app(state: State<AppState>, id: String, bundle_id: String) -> Result<(), IvmError> {
    let manager = state.manager.lock().unwrap();
    manager.launch_app(&id, &bundle_id)
}

#[tauri::command]
fn uninstall_app(state: State<AppState>, id: String, bundle_id: String) -> Result<(), IvmError> {
    let manager = state.manager.lock().unwrap();
    manager.uninstall_app(&id, &bundle_id)
}

#[tauri::command]
fn screenshot(state: State<AppState>, id: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.screenshot(&id, true)?)?)
}

#[tauri::command]
fn runtime_views(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.runtime_views())?)
}

#[tauri::command]
fn connect_remote(state: State<AppState>, url: String, pairing_code: Option<String>, token: Option<String>, client_name: Option<String>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.connect_remote(&url, pairing_code.as_deref(), token.as_deref(), client_name.as_deref())?)?)
}

#[tauri::command]
fn disconnect_remote(state: State<AppState>, revoke: bool) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.disconnect_remote(revoke)?)?)
}

#[tauri::command]
fn connection_status(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.connection_status())?)
}

#[tauri::command]
fn list_snapshots(state: State<AppState>, device_id: Option<String>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.list_snapshots(device_id.as_deref())?)?)
}

#[tauri::command]
fn create_data_snapshot(state: State<AppState>, device_id: String, name: String, description: String) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.create_data_snapshot(&device_id, &name, &description)?)?)
}

#[tauri::command]
fn restore_snapshot(state: State<AppState>, id: String) -> Result<String, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(manager.restore_snapshot(&id)?)
}

#[tauri::command]
fn delete_snapshot(state: State<AppState>, id: String) -> Result<(), IvmError> {
    let manager = state.manager.lock().unwrap();
    manager.delete_snapshot(&id)
}

#[tauri::command]
fn run_diagnostics(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.run_diagnostics())?)
}

#[tauri::command]
fn profiles(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.profiles())?)
}

#[tauri::command]
fn os_catalog(state: State<AppState>) -> Result<serde_json::Value, IvmError> {
    let manager = state.manager.lock().unwrap();
    Ok(serde_json::to_value(manager.os_catalog())?)
}

#[tauri::command]
fn version() -> Result<serde_json::Value, IvmError> {
    Ok(serde_json::json!({"name": "iVM", "version": ivm_core::APP_VERSION}))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let manager = DeviceManager::new(None).expect("cannot create device manager");
    tauri::Builder::default()
        .manage(AppState { manager: Mutex::new(manager) })
        .invoke_handler(tauri::generate_handler![
            list_devices, create_device, start_device, stop_device, restart_device, delete_device,
            export_device_config, import_device_config, open_device_folder, inspect_package,
            install_package, list_apps, launch_app, uninstall_app, screenshot, runtime_views,
            connect_remote, disconnect_remote, connection_status,             list_snapshots, create_data_snapshot,
            restore_snapshot, delete_snapshot, run_diagnostics, profiles, os_catalog, version
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
