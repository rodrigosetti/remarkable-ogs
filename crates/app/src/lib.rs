pub mod library;

use std::{env, path::PathBuf};

/// Device data lives outside the package. Acceptance runs can isolate it with
/// `GOBAN_OFFLINE_DIR` without changing the host's home directory.
#[must_use]
pub fn device_data_directory() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("GOBAN_OFFLINE_DIR") {
        return Some(dir.into());
    }
    let home = if cfg!(all(target_arch = "arm", target_os = "linux")) {
        PathBuf::from("/home/root")
    } else {
        env::var_os("HOME")?.into()
    };
    Some(home.join(".goban"))
}
