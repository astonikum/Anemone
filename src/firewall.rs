// macOS only. Own one PF anchor and one enable token, never replace the main ruleset.
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    net::IpAddr,
    process::{Command, Stdio},
};

pub struct Guard {
    anchor: String,
    token: String,
}
fn pf(args: &[&str], input: &str) -> Result<String> {
    let mut child = Command::new("/sbin/pfctl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(input.as_bytes())?;
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "PF недоступен. Для Kill Switch в TUN нужны права администратора"
    );
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}
impl Guard {
    pub fn install(peers: &[(IpAddr, u16)], interface: &str) -> Result<Self> {
        ensure!(
            interface
                .strip_prefix("utun")
                .is_some_and(|s| s.parse::<u16>().is_ok())
        );
        ensure!(
            pf(&["-sr"], "")?.contains("anchor \"com.apple/*\""),
            "Не найден системный якорь PF"
        );
        let anchor = format!("com.apple/anemone-{}", std::process::id());
        let mut rules = format!(
            "pass out quick on lo0 all no state\npass out quick on {interface} all no state\n"
        );
        for (remote, port) in peers {
            rules.push_str(&format!(
                "pass out quick proto tcp to {remote} port {port} no state\n"
            ));
        }
        rules.push_str("block drop out quick all\n");
        pf(&["-n", "-a", &anchor, "-f", "-"], &rules)?;
        let info = pf(&["-E"], "")?;
        let token = info
            .lines()
            .find_map(|s| s.trim().strip_prefix("Token :"))
            .map(str::trim)
            .context("PF не вернул токен")?
            .to_owned();
        let guard = Self { anchor, token };
        pf(&["-a", &guard.anchor, "-f", "-"], &rules)?;
        Ok(guard)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        if pf(&["-a", &self.anchor, "-F", "rules"], "").is_err() {
            eprintln!("Не удалось снять блокировку PF {}", self.anchor);
        }
        let _ = pf(&["-X", &self.token], "");
    }
}
