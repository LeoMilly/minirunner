fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "snapshot",
            "save_config",
            "set_secret",
            "delete_secret",
            "pause",
            "resume",
            "emergency_drain",
            "sync_now",
            "restart_worker",
            "evict_cache",
            "cleanup_cache",
            "launch_agent_status",
            "set_launch_agent",
            "check_environment",
            "install_colima",
            "start_github_manifest_flow",
            "detect_github_installation",
            "test_github_connection",
            "set_ui_locale",
        ]),
    ))
    .expect("failed to run tauri-build");
}
