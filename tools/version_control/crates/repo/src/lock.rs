use crate::{RepoError, Result};
use std::{fs, io::{self, Write}, path::{Path, PathBuf}};

/// Lock exclusivo entre procesos (`create_new`). Un lock cuyo pid ya no existe se considera huérfano y se roba.
pub(crate) struct RepoLock { path: PathBuf }

#[cfg(target_os = "linux")]
fn pid_alive(pid: u32) -> bool { Path::new(&format!("/proc/{pid}")).exists() }
#[cfg(not(target_os = "linux"))]
fn pid_alive(_: u32) -> bool { true } // sin forma portable de saberlo: conservador

impl RepoLock {
    pub fn acquire(path: &Path) -> Result<Self> {
        for _ in 0..3 {
            match fs::OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => { let _ = write!(f, "{}", std::process::id()); return Ok(Self { path: path.to_path_buf() }); }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let pid = fs::read_to_string(path).ok().and_then(|s| s.trim().parse::<u32>().ok());
                    match pid {
                        Some(p) if !pid_alive(p) => { let _ = fs::remove_file(path); }
                        Some(p) => return Err(RepoError::Locked(p)),
                        None => std::thread::sleep(std::time::Duration::from_millis(20)), // otro proceso aún está escribiendo su pid
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(RepoError::Locked(0))
    }
}
impl Drop for RepoLock { fn drop(&mut self) { let _ = fs::remove_file(&self.path); } }
