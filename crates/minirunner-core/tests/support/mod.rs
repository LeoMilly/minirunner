use super::LinuxRuntime;

/// macOS TMPDIR is normally outside Colima's shared filesystem. Keep both
/// smoke tests on a shared path without changing the real supervisor's state.
pub fn environment() -> (LinuxRuntime, tempfile::TempDir) {
    let runtime = match std::env::var("MINIRUNNER_TEST_RUNTIME").as_deref() {
        Ok("colima") | Err(std::env::VarError::NotPresent) => LinuxRuntime::Colima,
        Ok("orbstack") => LinuxRuntime::OrbStack,
        Ok("docker") => LinuxRuntime::Docker,
        _ => panic!("MINIRUNNER_TEST_RUNTIME must be colima, orbstack or docker"),
    };
    let root = tempfile::Builder::new()
        .prefix(".MiniRunner smoke, ")
        .tempdir_in(dirs::home_dir().expect("home directory"))
        .expect("create an isolated runner directory under HOME");
    (runtime, root)
}
