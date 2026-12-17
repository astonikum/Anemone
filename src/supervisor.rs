//! A desktop connection is owned by a separate, non-UI process. The only
//! writer of its control pipe belongs to the UI. Even SIGKILL closes it.
use crate::{core, policy::Policy};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const ARG: &str = "--anemone-core-worker";
#[derive(Serialize, Deserialize)]
enum Request {
    Connect {
        link: String,
        tun: bool,
        service: String,
        policy: Policy,
        #[serde(default)]
        cli: bool,
    },
    Probe {
        link: String,
        policy: Option<Policy>,
    },
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Ready { api: u16, http: u16, socks: u16 },
    Failed(String),
    Locked,
}

pub struct Session {
    worker: Child,
    pub api: u16,
    pub http: u16,
    pub socks: u16,
    locked: mpsc::Receiver<()>,
}
impl Session {
    fn spawn(request: Request) -> Result<Self> {
        let mut cmd = Command::new(std::env::current_exe()?);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if matches!(request, Request::Connect { cli: false, .. }) {
            cmd.stderr(Stdio::piped());
        }
        let mut worker = cmd
            .arg(ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(stderr) = worker.stderr.take() {
            crate::monitor::capture(stderr);
        }
        let (tx, locked) = mpsc::channel();
        let mut session = Self {
            worker,
            locked,
            api: 0,
            http: 0,
            socks: 0,
        };
        let input = session.worker.stdin.as_mut().unwrap();
        serde_json::to_writer(&mut *input, &request)?;
        input.write_all(b"\n")?;
        let mut lines = BufReader::new(session.worker.stdout.take().unwrap()).lines();
        let line = lines
            .next()
            .context("Процесс управления Xray остановлен")??;
        match serde_json::from_str(&line)? {
            Reply::Ready { api, http, socks } => {
                session.api = api;
                session.http = http;
                session.socks = socks;
            }
            Reply::Failed(msg) => bail!("{msg}"),
            Reply::Locked => bail!("Не удалось запустить Xray"),
        }
        thread::spawn(move || {
            if let Some(Ok(s)) = lines.next()
                && matches!(serde_json::from_str(&s), Ok(Reply::Locked))
            {
                let _ = tx.send(());
            }
        });
        Ok(session)
    }
    pub fn ended(&mut self) -> bool {
        self.locked.try_recv().is_ok() || matches!(self.worker.try_wait(), Ok(Some(_)))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        drop(self.worker.stdin.take());
        // Reap only after the worker has restored the proxy and waited for Xray.
        let _ = self.worker.wait();
    }
}
pub fn start(link: &str, tun: bool, service: &str, policy: &Policy) -> Result<Session> {
    connect(link, tun, service, policy, false)
}
pub fn connect_cli(link: &str, tun: bool, service: &str, policy: &Policy) -> Result<Session> {
    connect(link, tun, service, policy, true)
}
fn connect(link: &str, tun: bool, service: &str, policy: &Policy, cli: bool) -> Result<Session> {
    Session::spawn(Request::Connect {
        cli,
        link: link.into(),
        tun,
        service: service.into(),
        policy: policy.clone(),
    })
}
pub fn local(link: &str, policy: Option<&Policy>) -> Result<Session> {
    Session::spawn(Request::Probe {
        link: link.into(),
        policy: policy.cloned(),
    })
}

pub fn active() -> Result<bool> {
    let path = crate::path().join("session.lock");
    if !path.try_exists()? {
        return Ok(false);
    }
    let file = File::options().read(true).write(true).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(e) => Err(e.into()),
    }
}

pub fn disconnect() -> Result<()> {
    if active()? {
        drop(Lease::acquire(&crate::path(), true)?);
    }
    Ok(())
}

struct Lease {
    _file: File,
    stop: PathBuf,
}
impl Lease {
    fn acquire(dir: &Path, replace: bool) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = |name: &str| {
            File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(dir.join(name))
        };
        let serial = lock("connect.lock")?;
        serial.try_lock().context("Подключение уже выполняется")?;
        let file = lock("session.lock")?;
        let stop = dir.join("session.stop");
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                ensure!(replace, "Сеанс уже активен");
                File::create(&stop)?;
                let deadline = Instant::now() + Duration::from_secs(8);
                loop {
                    thread::sleep(Duration::from_millis(50));
                    if file.try_lock().is_ok() {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "Не удалось завершить предыдущий сеанс Anemone"
                    );
                }
            }
            Err(e) => return Err(e.into()),
        }
        if stop.exists() {
            fs::remove_file(&stop)?;
        }
        Ok(Self { _file: file, stop })
    }
}
fn reply(message: Reply) -> Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &message)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
fn serve() -> Result<()> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let request: Request = serde_json::from_str(&line)?;
    let (tx, closed) = mpsc::channel();
    thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0u8]);
        let _ = tx.send(());
    });
    let lease = match request {
        Request::Connect { cli, .. } => Some(Lease::acquire(&crate::path(), !cli)?),
        Request::Probe {
            policy: Some(_), ..
        } => Some(Lease::acquire(&crate::path(), false)?),
        Request::Probe { .. } => None,
    };
    if closed.try_recv().is_ok() {
        return Ok(());
    }
    let (mut engine, http, socks, kill) = match request {
        Request::Probe { link, policy } => {
            let (engine, http, socks) = core::launch_local(&link, policy.as_ref())?;
            (engine, http, socks, false)
        }
        Request::Connect {
            link,
            tun,
            service,
            policy,
            ..
        } => {
            #[cfg(target_os = "macos")]
            crate::legacy::cleanup(&service)?;
            if closed.try_recv().is_ok() {
                return Ok(());
            }
            (
                core::start_engine(&link, tun, &service, &policy)?,
                0,
                0,
                policy.kill,
            )
        }
    };
    reply(Reply::Ready {
        api: engine.api,
        http,
        socks,
    })?;
    let mut locked = false;
    loop {
        if !matches!(
            closed.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) || lease.as_ref().is_some_and(|l| l.stop.exists())
        {
            break;
        }
        if !locked && engine.ended() {
            if !kill {
                break;
            }
            locked = true;
            reply(Reply::Locked)?;
        }
    }
    drop(engine);
    drop(lease);
    Ok(())
}
pub fn run() {
    if let Err(e) = serve() {
        let _ = reply(Reply::Failed(format!("{e:#}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lease_waits_for_prior_owner_to_finish() {
        let dir = std::env::temp_dir().join(format!("anemone-lock-{}", std::process::id()));
        let first = Lease::acquire(&dir, true).unwrap();
        assert!(Lease::acquire(&dir, false).is_err());
        assert!(!first.stop.exists());
        let next = dir.clone();
        let t = thread::spawn(move || Lease::acquire(&next, true).unwrap());
        let end = Instant::now() + Duration::from_secs(2);
        while !first.stop.exists() {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!t.is_finished());
        drop(first);
        let second = t.join().unwrap();
        assert!(!second.stop.exists());
        drop(second);
        fs::remove_dir_all(dir).unwrap();
    }
}
