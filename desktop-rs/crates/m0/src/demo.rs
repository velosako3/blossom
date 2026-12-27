// SPDX-License-Identifier: AGPL-3.0-or-later
//! Starts `m0-server` with the covers and the track installed next to this program, for a start by double click.

use std::error::Error;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// The running server. It quits by itself when this program does, however that happens.
pub struct Server {
    process: Child,
    pub base: String,
}

impl Server {
    pub fn start() -> Result<Self, Box<dyn Error>> {
        let program = std::env::current_exe()?;
        let folder = program.parent().ok_or("no program folder")?;
        let mut command = Command::new(folder.join(format!("m0-server{}", std::env::consts::EXE_SUFFIX)));
        command.arg(folder.join("covers")).arg(folder.join("loop.webm")).arg("0").stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let mut process = command.spawn().map_err(|e| format!("m0-server: {e}"))?;
        let mut port = String::new();
        BufReader::new(process.stdout.take().ok_or("no output")?).read_line(&mut port)?;
        let port: u16 = port.trim().parse().map_err(|_| "m0-server did not start")?;
        Ok(Self { process, base: format!("http://127.0.0.1:{port}") })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
