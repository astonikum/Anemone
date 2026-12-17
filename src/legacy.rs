//! Recover pre-supervisor macOS sessions only. Do not kill by name or port.
use anyhow::{Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
fn trusted_paths(exe: &Path) -> Vec<PathBuf> {
    let mut paths = vec![exe.with_file_name("xray")];
    // A workspace .app can replace a previous cargo run and vice versa.
    for parent in exe.ancestors() {
        if parent.file_name().is_some_and(|s| s == "target")
            && let Some(root) = parent.parent()
            && root.join("Cargo.toml").is_file()
            && root.join("src/core.rs").is_file()
        {
            paths.push(root.join("bin/xray"));
            paths.push(parent.join("Anemone.app/Contents/MacOS/xray"));
            break;
        }
    }
    paths
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect()
}
fn output(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
fn owned(pid: &str, paths: &[PathBuf]) -> bool {
    let args = output("/bin/ps", &["-ww", "-p", pid, "-o", "ppid=,args="]);
    let Some(rest) = args.trim().strip_prefix("1 ") else {
        return false;
    };
    let Some(path) = rest.trim_start().strip_suffix(" run -c stdin:") else {
        return false;
    };
    let Ok(path) = Path::new(path).canonicalize() else {
        return false;
    };
    if !paths.contains(&path) {
        return false;
    }
    output("/usr/sbin/lsof", &["-a", "-p", pid, "-d", "txt", "-Fn"])
        .lines()
        .any(|l| l.strip_prefix('n').is_some_and(|s| Path::new(s) == path))
}
pub fn cleanup(service: &str) -> Result<()> {
    let paths = trusted_paths(&std::env::current_exe()?);
    let uid = output("/usr/bin/id", &["-u"]);
    for pid in output("/usr/bin/pgrep", &["-U", uid.trim(), "-x", "xray"]).lines() {
        if pid.parse::<u32>().is_err() || !owned(pid, &paths) {
            continue;
        }
        let listeners = output(
            "/usr/sbin/lsof",
            &["-nP", "-a", "-p", pid, "-iTCP", "-sTCP:LISTEN", "-Fn"],
        );
        let ports: Vec<_> = listeners
            .lines()
            .filter_map(|l| l.strip_prefix("n127.0.0.1:"))
            .collect();
        if !owned(pid, &paths) {
            continue;
        }
        for signal in ["-TERM", "-KILL"] {
            if !owned(pid, &paths) {
                break;
            }
            let _ = output("/bin/kill", &[signal, pid]);
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                if !owned(pid, &paths) {
                    break;
                }
            }
        }
        ensure!(
            !owned(pid, &paths),
            "Не удалось остановить старый Xray Anemone"
        );
        if service.is_empty() || service.starts_with('-') {
            continue;
        }
        for kind in ["webproxy", "securewebproxy"] {
            let old = output("/usr/sbin/networksetup", &[&format!("-get{kind}"), service]);
            let port = old.lines().find_map(|l| l.strip_prefix("Port: "));
            if old.starts_with("Enabled: Yes")
                && old.contains("Server: 127.0.0.1\n")
                && port.is_some_and(|p| ports.contains(&p))
                && old.contains("Authenticated Proxy Enabled: 0")
            {
                let _ = output(
                    "/usr/sbin/networksetup",
                    &[&format!("-set{kind}state"), service, "off"],
                );
            }
        }
    }
    Ok(())
}
