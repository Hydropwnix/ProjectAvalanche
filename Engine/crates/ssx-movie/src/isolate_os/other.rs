use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

use super::Spawned;

pub struct Process(Child);
pub struct Status(ExitStatus);

impl Process {
    pub fn id(&self) -> u32 {
        self.0.id()
    }
    pub fn try_wait(&mut self) -> std::io::Result<Option<Status>> {
        self.0.try_wait().map(|s| s.map(Status))
    }
    pub fn kill(&mut self) -> std::io::Result<()> {
        self.0.kill()
    }
    pub fn wait(&mut self) -> std::io::Result<Status> {
        self.0.wait().map(Status)
    }
}

impl Status {
    pub fn by_sandbox(&self) -> bool {
        false
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

pub fn spawn(exe: &Path, mode: Option<&str>) -> Result<Spawned, String> {
    let mut child = Command::new(exe)
        .args(mode)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("the movie decoder's program {} did not start: {e}", exe.display()))?;
    let (Some(i), Some(o), Some(e)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("the movie decoder's pipes".into());
    };
    let file = |fd: OwnedFd| File::from(fd);
    Ok(Spawned { process: Process(child), stdin: file(i.into()), stdout: file(o.into()), stderr: file(e.into()) })
}

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod policy;

#[cfg(not(target_os = "macos"))]
mod policy {
    use crate::isolate_os::Seal;

    pub fn prepare(_: Seal) -> Result<(), String> {
        Err("this system has no sandbox for the movie decoder (Linux on x86-64, Windows and macOS have one)".into())
    }

    pub fn seal(_: Seal) -> Result<(), String> {
        Err("this system has no sandbox for the movie decoder".into())
    }

    pub fn measure_from_here() -> Result<(), String> {
        Err("the sandbox's list is measured on Linux".into())
    }
}

pub(crate) use policy::{measure_from_here, prepare, seal};
