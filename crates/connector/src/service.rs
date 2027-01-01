use std::io;

#[cfg(target_os = "linux")]
mod system {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::{fs, io};

    const NAME: &str = "livra-node-connector.service";

    fn root() -> bool {
        fs::read_to_string("/proc/self/status").is_ok_and(|text| text.lines().any(|line| line.strip_prefix("Uid:").and_then(|list| list.split_whitespace().nth(1)) == Some("0")))
    }

    fn file() -> Option<PathBuf> {
        if root() {
            return Some(PathBuf::from("/etc/systemd/system").join(NAME));
        }
        Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/systemd/user").join(NAME))
    }

    fn run(program: &str, words: &[&str]) -> io::Result<()> {
        let done = Command::new(program).args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
        done.success().then_some(()).ok_or_else(|| io::Error::other(format!("{program} failed")))
    }

    fn control(words: &[&str]) -> io::Result<()> {
        let all = if root() { words.to_vec() } else { [&["--user"], words].concat() };
        run("systemctl", &all)
    }

    pub fn supported() -> bool {
        PathBuf::from("/run/systemd/system").is_dir()
    }

    pub fn enabled() -> bool {
        file().is_some_and(|path| path.is_file())
    }

    pub fn enable() -> io::Result<()> {
        let path = file().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
        let program = std::env::current_exe()?;
        let home = std::env::var("LNC_HOME").map(|home| format!("Environment=\"LNC_HOME={home}\"\n")).unwrap_or_default();
        let target = if root() { "multi-user.target" } else { "default.target" };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, format!("[Unit]\nDescription=Livra Node Connector\nAfter=network-online.target\n\n[Service]\nExecStart=\"{}\" run\n{home}Restart=always\nRestartSec=5\nNoNewPrivileges=true\n\n[Install]\nWantedBy={target}\n", program.display()))?;
        let started = control(&["daemon-reload"]).and_then(|()| control(&["enable", "--now", NAME]));
        if started.is_err() {
            let _ = fs::remove_file(&path);
            return started;
        }
        if !root() {
            let _ = run("loginctl", &["enable-linger"]);
        }
        Ok(())
    }

    pub fn disable() -> io::Result<()> {
        control(&["disable", "--now", NAME])?;
        if let Some(path) = file() {
            fs::remove_file(path)?;
        }
        control(&["daemon-reload"])
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use std::io;

    pub fn supported() -> bool {
        false
    }

    pub fn enabled() -> bool {
        false
    }

    pub fn enable() -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn disable() -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub fn supported() -> bool {
    system::supported()
}

pub fn enabled() -> bool {
    system::enabled()
}

pub fn toggle() -> io::Result<()> {
    if enabled() { system::disable() } else { system::enable() }
}
