use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::*};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::{
    io::Write,
    net::{TcpListener, TcpStream, ToSocketAddrs},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};
use url::Url;
fn installation() -> Result<String> {
    let path = crate::path().join("installation");
    std::fs::create_dir_all(crate::path())?;
    if !path.exists() {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|_| anyhow::anyhow!("Ошибка генерации ID"))?;
        let hex = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?
            .write_all(hex.as_bytes())?;
    }
    let id = std::fs::read_to_string(path)?;
    ensure!(id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()));
    Ok(id)
}
pub fn fetch(source: &str) -> Result<String> {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(18)));
    let provider = Url::parse(source)?.host_str() == Some("sub.okoshkovpn.com");
    let agent = config
        .max_redirects(if provider { 0 } else { 4 })
        .build()
        .new_agent();
    let mut req = agent.get(source).header(
        "User-Agent",
        if provider {
            "Happ/3.0.0 (compatible; Anemone/0.1)"
        } else {
            "Anemone/0.1"
        },
    );
    if provider {
        req = req
            .header("X-Hwid", installation()?)
            .header(
                "X-Device-OS",
                if cfg!(target_os = "macos") {
                    "macOS"
                } else {
                    std::env::consts::OS
                },
            )
            .header("X-Device-Model", std::env::consts::ARCH);
    }
    let response = req.call()?;
    ensure!(response.status().is_success(), "Ошибка подписки");
    let mut response = response;
    Ok(response
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_to_string()?)
}
pub fn parse(data: &str) -> Result<Vec<String>> {
    let data = data.trim_start_matches('\u{feff}').trim();
    let decoded;
    let text = if data.starts_with(['[', '{']) || data.contains("://") {
        data
    } else {
        let s = data.split_whitespace().collect::<String>();
        decoded = String::from_utf8(
            STANDARD
                .decode(&s)
                .or_else(|_| URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')))?,
        )?;
        &decoded
    };
    if text.trim_start().starts_with(['[', '{']) {
        return crate::subscription::profiles(text);
    }
    let links: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| node(s).is_ok())
        .take(500)
        .map(String::from)
        .collect();
    ensure!(!links.is_empty(), "Нет поддерживаемых серверов");
    Ok(links)
}
pub struct Node {
    pub title: String,
    pub proto: String,
    pub host: String,
    pub port: u16,
    pub(crate) out: Value,
}
pub(crate) fn network(value: &str) -> Result<&'static str> {
    Ok(match value.to_ascii_lowercase().as_str() {
        "tcp" | "raw" => "tcp",
        "xhttp" | "splithttp" => "xhttp",
        "ws" | "websocket" => "ws",
        "grpc" => "grpc",
        "httpupgrade" => "httpupgrade",
        _ => bail!("Неподдерживаемый транспорт"),
    })
}
pub fn node(s: &str) -> Result<Node> {
    let u = Url::parse(s.lines().next().context("Нет адреса")?)?;
    let proto = u.scheme();
    ensure!(matches!(proto, "vless" | "trojan"));
    let host = u
        .host_str()
        .context("host")?
        .trim_matches(['[', ']'])
        .to_string();
    let port = u.port().context("port")?;
    ensure!(
        !(port == 1 && matches!(host.as_str(), "127.0.0.1" | "0.0.0.0" | "localhost" | "::1")),
        "Служебная запись провайдера"
    );
    let key = percent_decode_str(u.username()).decode_utf8()?.to_string();
    ensure!(!key.is_empty() && u.password().is_none() && port > 0);
    let q = |k: &str, d: &str| {
        u.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| d.into())
    };
    let net = network(&q("type", "tcp"))?;
    let sec = q("security", if proto == "trojan" { "tls" } else { "none" }).to_ascii_lowercase();
    ensure!(
        matches!(sec.as_str(), "tls" | "none" | "reality"),
        "Неподдерживаемая защита"
    );
    let mut stream = json!({"network":net,"security":sec});
    let sni = q("sni", &host);
    if sec == "reality" {
        ensure!(
            matches!(net, "tcp" | "xhttp" | "grpc"),
            "REALITY несовместим с транспортом"
        );
        let key = q("pbk", &q("publicKey", &q("password", "")));
        ensure!(!key.is_empty(), "Нет ключа REALITY");
        stream["realitySettings"] = json!({"serverName":sni,"fingerprint":q("fp","chrome"),"publicKey":key,"shortId":q("sid",""),"spiderX":q("spx","")});
        let verify = q("pqv", &q("mldsa65Verify", ""));
        if !verify.is_empty() {
            stream["realitySettings"]["mldsa65Verify"] = json!(verify);
        }
    }
    if sec == "tls" {
        stream["tlsSettings"] = json!({"serverName":sni,"fingerprint":q("fp","chrome")});
        for (param, field) in [
            ("vcn", "verifyPeerCertByName"),
            ("pcs", "pinnedPeerCertSha256"),
        ] {
            let value = q(param, "");
            if !value.is_empty() {
                stream["tlsSettings"][field] = json!(value);
            }
        }
    }
    let mask = q("fm", "");
    if !mask.is_empty() {
        let mask: Value = serde_json::from_str(&mask)?;
        let tcp = mask["tcp"].as_array().context("finalmask.tcp")?;
        ensure!(
            tcp.len() == 1
                && tcp[0]["type"] == "fragment"
                && tcp[0]["settings"]["packets"] == "tlshello"
        );
        stream["finalmask"] = json!({"tcp":tcp});
    }
    if net == "tcp" {
        match q("headerType", "none").as_str() {
            "none" | "" => {}
            "http" => {
                let paths = q("path", "/");
                let hosts = q("host", &sni);
                stream["tcpSettings"]["header"] = json!({"type":"http","request":{
                    "path":paths.split(',').collect::<Vec<_>>(),
                    "headers":{"Host":hosts.split(',').collect::<Vec<_>>()}
                }});
            }
            _ => bail!("Неподдерживаемый TCP headerType"),
        }
    }
    if net == "grpc" {
        let mode = q("mode", "gun");
        ensure!(
            matches!(mode.as_str(), "gun" | "multi" | ""),
            "Неизвестный режим gRPC"
        );
        stream["grpcSettings"] = json!({"serviceName":q("serviceName",""),"authority":q("authority",""),"multiMode":mode=="multi"});
    }
    if matches!(net, "ws" | "xhttp" | "httpupgrade") {
        stream[format!("{net}Settings")] = json!({"path":q("path","/"),"host":q("host",&sni)});
    }
    if net == "xhttp" {
        let mode = q("mode", "auto");
        ensure!(
            matches!(
                mode.as_str(),
                "" | "auto" | "stream-one" | "stream-up" | "packet-up"
            ),
            "Неизвестный режим XHTTP"
        );
        stream["xhttpSettings"]["mode"] = json!(mode);
        let extra = q("extra", "");
        if !extra.is_empty() {
            let opts: Value = serde_json::from_str(&extra)?;
            ensure!(opts.is_object());
            stream["xhttpSettings"]["extra"] = opts;
        }
    }
    if sec == "tls" && !q("alpn", "").is_empty() {
        stream["tlsSettings"]["alpn"] = json!(q("alpn", "").split(',').collect::<Vec<_>>());
    }
    let settings = if proto == "vless" {
        json!({"vnext":[{"address":host,"port":port,"users":[{"id":key,"flow":q("flow",""),"encryption":q("encryption","none")}]}]})
    } else {
        json!({"servers":[{"address":host,"port":port,"password":key}]})
    };
    let out = json!({"protocol":proto,"tag":"vpn","settings":settings,"streamSettings":stream});
    let mut title = percent_decode_str(u.fragment().unwrap_or(&host))
        .decode_utf8_lossy()
        .into_owned();
    if host.parse::<std::net::IpAddr>().is_ok() {
        title = title.replace(&host, "Сервер");
    }
    Ok(Node {
        title,
        proto: if s.contains('\n') {
            format!("Авто (адресов {})", s.lines().count())
        } else {
            format!(
                "{} {}{}",
                proto.to_uppercase(),
                match net {
                    "grpc" => "gRPC",
                    "httpupgrade" => "HTTPUpgrade",
                    "xhttp" => "XHTTP",
                    "ws" => "WS",
                    _ => "TCP",
                },
                match sec.as_str() {
                    "tls" => " TLS",
                    "reality" => " REALITY",
                    _ => "",
                }
            )
        },
        host,
        port,
        out,
    })
}
pub fn ping(s: &str, fast: bool) -> Result<u128> {
    let n = node(s)?;
    let addr = (n.host.as_str(), n.port)
        .to_socket_addrs()
        .context("DNS")?
        .next()
        .context("Нет адреса DNS")?;
    let t = std::time::Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_secs(if fast { 1 } else { 3 }))?;
    Ok(t.elapsed().as_millis().max(1))
}
const HTTP: u16 = 10809;
const SOCKS: u16 = 10808;
fn config(n: Node, tun: bool, port: u16, api: u16) -> Value {
    transport_config(n, tun, port, SOCKS, api)
}
fn transport_config(n: Node, tun: bool, port: u16, socks: u16, api: u16) -> Value {
    let inbound = if tun && cfg!(target_os = "android") {
        json!({"protocol":"tun","settings":{"mtu":1500}})
    } else if tun {
        json!({"protocol":"tun","settings":{"mtu":1500,"autoSystemRoutingTable":["0.0.0.0/0","::/0"],"autoOutboundsInterface":"auto"}})
    } else {
        json!({"listen":"127.0.0.1","port":port,"protocol":"http","tag":"http","settings":{"allowTransparent":false}})
    };
    let mut inputs = vec![inbound];
    if !tun {
        inputs.push(json!({"listen":"127.0.0.1","port":socks,"protocol":"socks","tag":"socks","settings":{"auth":"noauth","udp":true,"ip":"127.0.0.1"}}));
    }
    json!({"log":{"loglevel":"warning"},"inbounds":inputs,"outbounds":[n.out],"stats":{},"policy":{"system":{"statsOutboundUplink":true,"statsOutboundDownlink":true}},"api":{"tag":"api","listen":format!("127.0.0.1:{api}"),"services":["StatsService"]}})
}
#[cfg(target_os = "android")]
fn binary() -> PathBuf {
    crate::android::binary()
}
#[cfg(not(target_os = "android"))]
fn binary() -> PathBuf {
    let name = if cfg!(windows) { "xray.exe" } else { "xray" };
    let local = std::env::current_exe().unwrap().with_file_name(name);
    if local.exists() {
        return local;
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("bin")
        .join(name);
    if cfg!(debug_assertions) && dev.exists() {
        dev
    } else {
        name.into()
    }
}
fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(cmd).args(args).output()?;
    let s = String::from_utf8_lossy(&out.stdout);
    ensure!(
        out.status.success() && !s.contains("** Error"),
        "Не удалось изменить системный прокси"
    );
    Ok(s.trim().into())
}
#[derive(Default)]
struct Proxy {
    undo: Vec<(String, Vec<String>)>,
}
impl Proxy {
    fn apply(&mut self, cmd: &str, args: &[&str], undo: &[&str]) -> Result<()> {
        run(cmd, args)?;
        self.undo
            .push((cmd.into(), undo.iter().map(|s| s.to_string()).collect()));
        Ok(())
    }
    fn enable(&mut self, service: &str, p: &str) -> Result<()> {
        match std::env::consts::OS {
            "macos" => {
                let cmd = "/usr/sbin/networksetup";
                ensure!(!service.starts_with('-') && !service.is_empty());
                for kind in ["webproxy", "securewebproxy"] {
                    let old = run(cmd, &[&format!("-get{kind}"), service])?;
                    ensure!(
                        old.starts_with("Enabled: No")
                            && !old.contains("Authenticated Proxy Enabled: 1"),
                        "Уже настроен прокси"
                    );
                    let val = |prefix: &str| {
                        old.lines()
                            .find_map(|s| s.strip_prefix(prefix))
                            .unwrap_or("")
                    };
                    let host = val("Server: ");
                    let port = val("Port: ");
                    ensure!(
                        host.is_empty() || host == "127.0.0.1",
                        "Сохранён другой прокси"
                    );
                    let set = format!("-set{kind}");
                    self.apply(
                        cmd,
                        &[&set, service, "127.0.0.1", p],
                        &[&format!("{set}state"), service, "off"],
                    )?;
                    let current = run(cmd, &[&format!("-get{kind}"), service])?;
                    ensure!(
                        current.starts_with("Enabled: Yes")
                            && current.contains("Server: 127.0.0.1")
                            && current.lines().any(|l| l == format!("Port: {p}")),
                        "Не удалось включить прокси для выбранной службы"
                    );
                    if !host.is_empty() && !port.is_empty() {
                        self.undo.push((
                            cmd.into(),
                            vec![set, service.into(), host.into(), port.into()],
                        ));
                    }
                }
                let active = run("/usr/sbin/scutil", &["--proxy"])?;
                for key in ["HTTP", "HTTPS"] {
                    ensure!(
                        active
                            .lines()
                            .any(|line| line.trim() == format!("{key}Port : {p}"))
                            && active.contains(&format!("{key}Proxy : 127.0.0.1"))
                            && active.contains(&format!("{key}Enable : 1")),
                        "Прокси не активен. Проверьте сетевую службу в настройках"
                    );
                }
            }
            "linux" => {
                let base = "org.gnome.system.proxy";
                ensure!(
                    run("gsettings", &["get", base, "mode"])? == "'none'",
                    "Прокси уже активен"
                );
                for kind in ["http", "https"] {
                    let schema = format!("{base}.{kind}");
                    for (k, v) in [("host", "127.0.0.1"), ("port", p)] {
                        let old = run("gsettings", &["get", &schema, k])?;
                        self.apply(
                            "gsettings",
                            &["set", &schema, k, v],
                            &["set", &schema, k, &old],
                        )?;
                    }
                }
                self.apply(
                    "gsettings",
                    &["set", base, "mode", "manual"],
                    &["set", base, "mode", "none"],
                )?;
            }
            "windows" => {
                const KEY: &str =
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
                let values = run("reg", &["query", KEY])?;
                let value = |name: &str| {
                    values.lines().find(|line| {
                        line.split_whitespace()
                            .next()
                            .is_some_and(|k| k.eq_ignore_ascii_case(name))
                    })
                };
                let enabled = value("ProxyEnable");
                ensure!(
                    enabled.is_none_or(|line| line.trim_end().ends_with("0x0"))
                        && value("ProxyServer").is_none(),
                    "Уже настроен прокси"
                );
                self.apply(
                    "reg",
                    &[
                        "add",
                        KEY,
                        "/v",
                        "ProxyServer",
                        "/d",
                        &format!("127.0.0.1:{p}"),
                        "/f",
                    ],
                    &["delete", KEY, "/v", "ProxyServer", "/f"],
                )?;
                self.apply(
                    "reg",
                    &[
                        "add",
                        KEY,
                        "/v",
                        "ProxyEnable",
                        "/t",
                        "REG_DWORD",
                        "/d",
                        "1",
                        "/f",
                    ],
                    if enabled.is_some() {
                        &[
                            "add",
                            KEY,
                            "/v",
                            "ProxyEnable",
                            "/t",
                            "REG_DWORD",
                            "/d",
                            "0",
                            "/f",
                        ]
                    } else {
                        &["delete", KEY, "/v", "ProxyEnable", "/f"]
                    },
                )?;
            }
            _ => bail!("Платформа не поддерживается"),
        }
        Ok(())
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        while let Some((cmd, args)) = self.undo.pop() {
            if run(&cmd, &args.iter().map(String::as_str).collect::<Vec<_>>()).is_err() {
                eprintln!("Проверьте системный прокси")
            }
        }
    }
}
#[cfg(not(target_os = "android"))]
pub use crate::supervisor::{Session, start};
#[cfg(target_os = "android")]
pub type Session = Engine;
#[cfg(target_os = "android")]
pub use start_engine as start;
impl Engine {
    pub fn ended(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}
pub struct Engine {
    #[cfg(target_os = "macos")]
    _guard: Option<crate::firewall::Guard>,
    #[cfg(target_os = "android")]
    _tunnel: Option<crate::android::Tunnel>,
    #[cfg(target_os = "android")]
    _hold: Option<std::os::fd::OwnedFd>,
    pub child: Child,
    proxy: Option<Proxy>,
    pub api: u16,
}
impl Drop for Engine {
    fn drop(&mut self) {
        // The proxy guard is dropped only after the child has been reaped.
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        #[cfg(unix)]
        {
            let _ = Command::new(if cfg!(target_os = "android") {
                "/system/bin/kill"
            } else {
                "/bin/kill"
            })
            .args(["-TERM", &self.child.id().to_string()])
            .status();
            for _ in 0..20 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn spawn_xray(mut cmd: Command, data: &mut Value) -> std::io::Result<Child> {
    data["log"]["loglevel"] = json!("info");
    cmd.args(["run", "-c", "stdin:"]).stdin(Stdio::piped());
    // Worker stdout is reserved for the JSON control protocol.
    #[cfg(not(target_os = "android"))]
    return cmd.stdout(std::io::stderr()).spawn();
    #[cfg(target_os = "android")]
    {
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        crate::monitor::capture(child.stdout.take().unwrap());
        crate::monitor::capture(child.stderr.take().unwrap());
        Ok(child)
    }
}
#[cfg(not(target_os = "android"))]
// Never let a direct routing exception turn a failed VPN into a successful test.
pub(crate) fn launch_local(
    link: &str,
    policy: Option<&crate::policy::Policy>,
) -> Result<(Engine, u16, u16)> {
    let a = TcpListener::bind("127.0.0.1:0")?;
    let b = TcpListener::bind("127.0.0.1:0")?;
    let port = a.local_addr()?.port();
    let api = b.local_addr()?.port();
    let c = TcpListener::bind("127.0.0.1:0")?;
    let socks = c.local_addr()?.port();
    let mut data = transport_config(node(link)?, false, port, socks, api);
    if let Some(policy) = policy {
        ensure!(!policy.kill, "Локальный режим не поддерживает Kill Switch");
        policy.apply(&mut data, false)?;
    } else {
        data["inbounds"].as_array_mut().unwrap().truncate(1);
    }
    crate::pool::configure(&mut data, link)?;
    drop((a, b, c));
    let cmd = Command::new(binary());
    let child = spawn_xray(cmd, &mut data)?;
    let mut session = Engine {
        child,
        proxy: None,
        api,
        #[cfg(target_os = "macos")]
        _guard: None,
    };
    session
        .child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())?;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(35));
        if let Some(status) = session.child.try_wait()? {
            bail!("Xray завершился ({status})");
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok()
            && (policy.is_none() || TcpStream::connect(("127.0.0.1", socks)).is_ok())
        {
            wait_pool(api, link);
            return Ok((session, port, if policy.is_some() { socks } else { 0 }));
        }
    }
    bail!("Таймаут запуска Xray")
}
pub fn check_ports() -> Result<()> {
    for p in [HTTP, SOCKS] {
        let _reservation = TcpListener::bind(("127.0.0.1", p))
            .with_context(|| format!("Порт {p} занят. Отключите другой прокси, например Happ"))?;
    }
    Ok(())
}

pub fn start_engine(
    s: &str,
    tun: bool,
    service: &str,
    policy: &crate::policy::Policy,
) -> Result<Engine> {
    let a = TcpListener::bind("127.0.0.1:0")?;
    let api = a.local_addr()?.port();
    let port = HTTP;
    if !tun {
        check_ports()?;
    }
    drop(a);
    let n = node(s)?;
    let mut data = config(n, tun, port, api);
    policy.apply(&mut data, tun)?;
    crate::pool::configure(&mut data, s)?;
    ensure!(
        !policy.kill || !tun || cfg!(target_os = "android") || cfg!(target_os = "macos"),
        "Kill switch TUN для этой ОС недоступен"
    );
    #[cfg(target_os = "macos")]
    let guard = if policy.kill && tun {
        ensure!(
            !policy.lan && !policy.only && policy.direct.trim().is_empty(),
            "Kill Switch TUN несовместим с прямыми маршрутами"
        );
        let mut peers = vec![];
        for out in data["outbounds"].as_array_mut().unwrap() {
            let field = match out["protocol"].as_str() {
                Some("vless") => "vnext",
                Some("trojan") => "servers",
                _ => continue,
            };
            let server = &mut out["settings"][field][0];
            let port = server["port"].as_u64().context("port")? as u16;
            let addr = (server["address"].as_str().context("address")?, port)
                .to_socket_addrs()?
                .find(|a| !policy.ipv4 || a.is_ipv4())
                .context("Не найден IP сервера")?
                .ip();
            server["address"] = json!(addr);
            peers.push((addr, port));
        }
        let name = format!("utun{}", 1000 + std::process::id() % 4000);
        data["inbounds"][0]["settings"]["name"] = json!(name);
        Some(crate::firewall::Guard::install(&peers, &name)?)
    } else {
        None
    };
    let cmd = Command::new(binary());
    #[cfg(target_os = "android")]
    let mut cmd = cmd;
    #[cfg(target_os = "android")]
    let (tunnel, _file) = crate::android::prepare(&mut cmd, policy.mtu.parse().unwrap_or(1500))?;
    let child = spawn_xray(cmd, &mut data).context("Не найден Xray")?;
    let mut session = Engine {
        #[cfg(target_os = "macos")]
        _guard: guard,
        #[cfg(target_os = "android")]
        _tunnel: Some(tunnel),
        #[cfg(target_os = "android")]
        _hold: policy.kill.then_some(_file),
        child,
        proxy: None,
        api,
    };
    session
        .child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())?;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(status) = session.child.try_wait()? {
            bail!("Xray завершился ({status}). Подробности в журнале Xray");
        }
        if TcpStream::connect(("127.0.0.1", api)).is_ok()
            && (tun
                || (TcpStream::connect(("127.0.0.1", port)).is_ok()
                    && TcpStream::connect(("127.0.0.1", SOCKS)).is_ok()))
        {
            wait_pool(api, s);
            if !tun {
                session
                    .proxy
                    .get_or_insert_default()
                    .enable(service, &port.to_string())?;
            }
            return Ok(session);
        }
    }
    bail!("Таймаут запуска Xray")
}
pub fn chosen(api: u16) -> Option<usize> {
    let out = Command::new(binary())
        .args([
            "api",
            "bi",
            &format!("--server=127.0.0.1:{api}"),
            "-timeout",
            "1",
            "auto",
        ])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .find_map(|s| s.strip_prefix("vpn-")?.parse().ok())
}
fn wait_pool(api: u16, link: &str) {
    if link.contains('\n') {
        for _ in 0..12 {
            if chosen(api).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}
pub fn stats(api: u16) -> Option<(u64, u64)> {
    let output = Command::new(binary())
        .args([
            "api",
            "statsquery",
            &format!("--server=127.0.0.1:{api}"),
            "-timeout",
            "1",
        ])
        .output()
        .ok()?;
    let v: Value = serde_json::from_slice(&output.stdout).ok()?;
    let read = |dir: &str| {
        let suffix = format!(">>>traffic>>>{dir}");
        v["stat"]
            .as_array()?
            .iter()
            .filter_map(|v| {
                let tag = v["name"]
                    .as_str()?
                    .strip_prefix("outbound>>>")?
                    .strip_suffix(&suffix)?;
                if tag != "vpn" && !tag.starts_with("vpn-") {
                    return None;
                }
                Some(
                    v["value"]
                        .as_u64()
                        .or_else(|| v["value"].as_str()?.parse().ok())
                        .unwrap_or(0),
                )
            })
            .reduce(u64::saturating_add)
    };
    Some((read("downlink")?, read("uplink")?))
}
#[cfg(test)]
mod tests {
    use super::*;
    const LINK: &str = "vless://6e648f7b-228a-4f02-a582-6b251cdfaf32@127.0.0.1:34443?security=tls&type=ws&path=%2Fedge#New%20York";
    #[test]
    fn subscription() {
        let links = parse(&STANDARD.encode(format!(
            "unsupported://x\n{LINK}\ntrojan://key@example.org:443#Paris"
        )))
        .unwrap();
        assert_eq!(links.len(), 2);
        let n = node(&links[0]).unwrap();
        assert_eq!(n.title, "New York");
        assert_eq!(n.out["streamSettings"]["wsSettings"]["path"], "/edge");
        assert!(parse("vless://invalid").is_err());
        assert!(parse("trojan://key@example.org:443?security=bad").is_err());
    }
    #[test]
    fn transport_import() {
        let config = json!({"remarks":"Test","outbounds":[
            {"protocol":"vless","settings":{"address":"::1","port":443,"id":"key"},
             "streamSettings":{"network":"splithttp","security":"reality",
                "realitySettings":{"password":"abc","shortId":"01","serverName":"example.org"},
                "splithttpSettings":{"mode":"packet-up","path":"/a?x=1&b=2","xPaddingBytes":"50-60"}}},
            {"protocol":"trojan","settings":{"servers":[{"address":"example.org","port":443,"password":"p%20@ss"}]},
             "streamSettings":{"network":"grpc","security":"tls","grpcSettings":{"serviceName":"svc","multiMode":true,"authority":"example.org"}}}
        ]});
        let profiles = parse(&STANDARD.encode(config.to_string())).unwrap();
        let links: Vec<_> = profiles[0].lines().collect();
        assert_eq!(links.len(), 2);
        let n = node(&links[0]).unwrap();
        assert_eq!(n.host, "::1");
        assert_eq!(n.proto, "VLESS XHTTP REALITY");
        let s = &n.out["streamSettings"];
        assert_eq!(s["realitySettings"]["publicKey"], "abc");
        assert_eq!(s["xhttpSettings"]["path"], "/a?x=1&b=2");
        assert_eq!(s["xhttpSettings"]["extra"]["xPaddingBytes"], "50-60");
        let t = node(&links[1]).unwrap();
        assert_eq!(t.out["settings"]["servers"][0]["password"], "p%20@ss");
        assert_eq!(
            t.out["streamSettings"]["grpcSettings"],
            json!({"serviceName":"svc","multiMode":true,"authority":"example.org"})
        );
        assert!(node("vless://key@example.org:443?security=reality&type=ws&pbk=abc").is_err());
        assert!(node("vless://key@example.org:443?type=xhttp&mode=invalid").is_err());
    }
    #[test]
    #[ignore = "requires local Xray 26.11.9"]
    fn xray_transports() {
        for query in [
            "type=tcp&security=tls",
            "type=raw&headerType=http&host=example.org&path=%2Fa",
            "type=TCP&security=REALITY&flow=xtls-rprx-vision",
            "type=xhttp&security=reality&mode=auto",
            "type=splithttp&security=tls&mode=packet-up",
            "type=xhttp&security=tls&mode=stream-one",
            "type=xhttp&security=tls&mode=stream-up",
            "type=grpc&security=reality&mode=multi&serviceName=test&authority=example.org",
            "type=websocket&security=tls&path=%2Fedge",
            "type=httpupgrade&security=tls&path=%2Fedge",
        ] {
            let link = format!(
                "{}?{query}&sni=example.org&pbk={}&sid=01",
                LINK.split_once('?').unwrap().0,
                URL_SAFE_NO_PAD.encode([7u8; 32])
            );
            let data = config(node(&link).unwrap(), false, 37071, 37072);
            let mut child = Command::new(binary())
                .args(["run", "-test", "-c", "stdin:"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(data.to_string().as_bytes())
                .unwrap();
            assert!(child.wait().unwrap().success(), "{query}");
        }
    }
    #[test]
    #[ignore = "requires local Xray 26.11.9"]
    fn xray_local() {
        for tun in [true, false] {
            let mut c = Command::new(binary())
                .args(["run", "-test", "-c", "stdin:"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            c.stdin
                .take()
                .unwrap()
                .write_all(
                    config(node(LINK).unwrap(), tun, 37071, 37072)
                        .to_string()
                        .as_bytes(),
                )
                .unwrap();
            assert!(c.wait().unwrap().success());
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = listener.local_addr().unwrap().port();
        let http = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        drop(listener);
        let mut child = Command::new(binary())
            .args(["run", "-c", "stdin:"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                transport_config(
                    node(LINK).unwrap(),
                    false,
                    http,
                    TcpListener::bind("127.0.0.1:0")
                        .unwrap()
                        .local_addr()
                        .unwrap()
                        .port(),
                    api,
                )
                .to_string()
                .as_bytes(),
            )
            .unwrap();
        let _guard = Engine {
            #[cfg(target_os = "android")]
            _tunnel: None,
            #[cfg(target_os = "android")]
            _hold: None,
            #[cfg(target_os = "macos")]
            _guard: None,
            child,
            proxy: None,
            api,
        };
        std::thread::sleep(Duration::from_secs(1));
        assert!(TcpStream::connect(("127.0.0.1", http)).is_ok());
        assert_eq!(stats(api), Some((0, 0)));
    }

    #[test]
    #[ignore = "explicit local profile check, requires Xray"]
    fn check_profile() {
        let settings: crate::Settings =
            serde_json::from_slice(&std::fs::read(crate::profile_file()).unwrap()).unwrap();
        assert!(!settings.groups.is_empty(), "Empty test profile");
        for (i, g) in settings.groups.iter().enumerate() {
            let links = if std::env::var_os("ANEMONE_REFRESH_TEST").is_some() {
                let Ok(body) = fetch(&g.source) else {
                    panic!("provider request failed")
                };
                parse(&body).unwrap()
            } else {
                g.links.clone()
            };
            assert_eq!(links.len(), g.links.len());
            for (j, s) in links.iter().enumerate() {
                let mut c = config(node(s).unwrap(), true, 37071, 37072);
                let policy = crate::policy::Policy {
                    lan: true,
                    only: true,
                    sniff: true,
                    ipv4: true,
                    block: "deny.example".into(),
                    vpn: "example.com".into(),
                    direct: "10.1.0.0/16".into(),
                    ..Default::default()
                };
                policy.apply(&mut c, true).unwrap();
                crate::pool::configure(&mut c, s).unwrap();
                let mut child = Command::new(binary())
                    .args(["run", "-test", "-c", "stdin:"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(c.to_string().as_bytes())
                    .unwrap();
                assert!(child.wait().unwrap().success(), "group {i} server {j}");
            }
            println!("group {} validated {} servers", i + 1, links.len());
        }
    }

    #[test]
    #[ignore = "explicit connectivity test with active subscription, without changing system settings"]
    fn proxy_smoke() {
        if std::env::var_os("ANEMONE_TEST_NETWORK").is_none() {
            return;
        }
        let settings: crate::Settings =
            serde_json::from_slice(&std::fs::read(crate::profile_file()).unwrap()).unwrap();
        let sockets: Vec<_> = (0..3)
            .map(|_| TcpListener::bind("127.0.0.1:0").unwrap())
            .collect();
        let ports: Vec<_> = sockets
            .iter()
            .map(|s| s.local_addr().unwrap().port())
            .collect();
        let (http, socks, api) = (ports[0], ports[1], ports[2]);
        let link = std::env::var("ANEMONE_TEST_INDEX")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|i| &settings.groups[0].links[i])
            .unwrap_or(&settings.selected);
        println!(
            "tested entry {:?}",
            settings.groups[0].links.iter().position(|l| l == link)
        );
        let mut data = transport_config(node(link).unwrap(), false, http, socks, api);
        settings.policy.apply(&mut data, false).unwrap();
        crate::pool::configure(&mut data, link).unwrap();
        drop(sockets);
        let mut child = Command::new(binary())
            .args(["run", "-c", "stdin:"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.to_string().as_bytes())
            .unwrap();
        let _session = Engine {
            #[cfg(target_os = "android")]
            _tunnel: None,
            #[cfg(target_os = "android")]
            _hold: None,
            child,
            proxy: None,
            api,
            #[cfg(target_os = "macos")]
            _guard: None,
        };
        std::thread::sleep(Duration::from_millis(650));
        let mut ok = true;
        for (scheme, p) in [("http", http), ("socks5h", socks)] {
            for url in ["https://telegram.org/", "https://chatgpt.com/"] {
                let out = Command::new("curl")
                    .args([
                        "-q",
                        "--noproxy",
                        "",
                        "-x",
                        &format!("{scheme}://127.0.0.1:{p}"),
                        "--max-time",
                        "12",
                        "-s",
                        "-o",
                        "/dev/null",
                        "-w",
                        "%{http_code} %{time_total}",
                        url,
                    ])
                    .output()
                    .unwrap();
                println!(
                    "{scheme} {url} {} (exit {:?})",
                    String::from_utf8_lossy(&out.stdout),
                    out.status.code()
                );
                ok &= out.status.success();
            }
        }
        let (down, up) = stats(api).unwrap();
        println!("bytes received {down} sent {up}");
        assert!(ok && down > 0 && up > 0);
    }
}

#[test]
#[ignore = "uses the bundled Xray and two loopback endpoints"]
fn xray_failover() {
    use std::{io::Read, thread, time::Instant};
    let a = TcpListener::bind("127.0.0.1:0").unwrap();
    let b = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut c = json!({"api":{"tag":"api","listen":format!("127.0.0.1:{api}")},"outbounds":[{}]});
    let link = "vless://key@127.0.0.1:443";
    crate::pool::configure(&mut c, &format!("{link}\n{link}")).unwrap();
    c["observatory"]["probeURL"] = json!("http://127.0.0.1:12345/test");
    c["observatory"]["probeInterval"] = json!("1s");
    for (i, s) in [&a, &b].iter().enumerate() {
        c["outbounds"][i] = json!({"tag":format!("vpn-{i}"),"protocol":"freedom","settings":{"redirect":s.local_addr().unwrap().to_string()}});
        s.set_nonblocking(true).unwrap();
    }
    let child = spawn_xray(Command::new(binary()), &mut c).unwrap();
    let mut engine = Engine {
        child,
        proxy: None,
        api,
        #[cfg(target_os = "macos")]
        _guard: None,
        #[cfg(target_os = "android")]
        _tunnel: None,
        #[cfg(target_os = "android")]
        _hold: None,
    };
    engine
        .child
        .stdin
        .take()
        .unwrap()
        .write_all(c.to_string().as_bytes())
        .unwrap();
    for target in [0, 1, 0] {
        let start = Instant::now();
        loop {
            for (i, s) in [&a, &b].iter().enumerate() {
                if let Ok((mut stream, _)) = s.accept()
                    && i == target
                {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .unwrap();
                    let _ = stream.read(&mut [0u8; 1024]);
                    let _ =
                        stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                }
            }
            if chosen(api) == Some(target) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "not switched to {target}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}
