#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod cli;
mod core;
mod earth;
#[cfg(target_os = "macos")]
mod firewall;
mod label;
#[cfg(target_os = "macos")]
mod legacy;
mod monitor;
mod policy;
mod pool;
mod subscription;
#[cfg(not(target_os = "android"))]
mod supervisor;
slint::include_modules!();
use anyhow::{Result, ensure};
use earth::Point;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Model, SharedString, VecModel};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::mpsc::{Sender, channel},
    thread,
    time::{Duration, Instant},
};
#[derive(Serialize, Deserialize, Default, Clone)]
struct Group {
    name: String,
    source: String,
    links: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Settings {
    groups: Vec<Group>,
    #[serde(default)]
    policy: policy::Policy,
    auto: bool,
    fast: bool,
    tun: bool,
    home: String,
    #[serde(default = "auto_location_default")]
    auto_location: bool,
    service: String,
    selected: String,
}
fn auto_location_default() -> bool {
    true
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            groups: vec![],
            policy: policy::Policy::default(),
            auto: true,
            fast: false,
            tun: false,
            home: String::new(),
            auto_location: true,
            service: "Wi-Fi".into(),
            selected: String::new(),
        }
    }
}
#[cfg(target_os = "android")]
fn path() -> PathBuf {
    android::home()
}
#[cfg(not(target_os = "android"))]
fn path() -> PathBuf {
    PathBuf::from(
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .unwrap(),
    )
    .join(".anemone")
}
fn profile_file() -> PathBuf {
    let dir = path();
    let current = dir.join("profile.json");
    if current.exists() {
        current
    } else {
        dir.join("settings.json")
    }
}
fn refreshed_selection(selected: &str, links: &[String]) -> String {
    if let Ok(old) = core::node(selected) {
        if let Some(link) = links
            .iter()
            .find(|l| core::node(l).is_ok_and(|n| n.title == old.title))
        {
            return link.clone();
        }
    }
    links[0].clone()
}
fn save(s: &Settings) -> Result<()> {
    save_to(s, &path())
}
fn save_to(s: &Settings, dir: &std::path::Path) -> Result<()> {
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let tmp = dir.join(format!("profile-{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).truncate(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    serde_json::to_writer(options.open(&tmp)?, s)?;
    fs::rename(tmp, dir.join("profile.json"))?;
    Ok(())
}
fn coords(s: &str) -> Option<Point> {
    let (a, b) = s.split_once(',')?;
    let p: Point = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (p.0.abs() <= 90. && p.1.abs() <= 180.).then_some(p)
}
fn locate(proxy: bool) -> Result<Point> {
    let proxy = if proxy {
        Some(ureq::Proxy::new("http://127.0.0.1:10809")?)
    } else {
        None
    };
    let agent = ureq::Agent::config_builder()
        .proxy(proxy)
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .new_agent();
    let get = |url: &str| -> Result<String> {
        Ok(agent
            .get(url)
            .header("User-Agent", "Anemone/0.1")
            .call()?
            .body_mut()
            .with_config()
            .limit(4096)
            .read_to_string()?)
    };
    if let Ok(body) = get("https://ipinfo.io/loc")
        && let Some(point) = coords(&body)
    {
        return Ok(point);
    }
    let body = get("https://ipwho.is/?fields=success,latitude,longitude")?;
    let data: serde_json::Value = serde_json::from_str(&body)?;
    ensure!(data["success"] == true);
    coords(&format!("{},{}", data["latitude"], data["longitude"]))
        .ok_or_else(|| anyhow::anyhow!("Нет координат"))
}
fn place(title: &str) -> (Image, Option<Point>) {
    if title.contains("🇪🇺") {
        return (
            Image::load_from_svg_data(include_bytes!("../ui/flags/eu.svg")).unwrap(),
            None,
        );
    }
    let lower = title.to_lowercase();
    macro_rules! cities{($(($cc:literal,$names:literal,$x:expr,$y:expr)),*)=>{$(
 let flag:String=$cc.bytes().map(|b|char::from_u32(0x1f1e6+(b-b'a')as u32).unwrap()).collect();
 if title.contains(&flag)||$names.split('|').any(|n|lower.contains(n)){
 return(Image::load_from_svg_data(include_bytes!(concat!("../ui/flags/",$cc,".svg"))).unwrap(),Some(($x,$y)))
 })*}}
    cities!(
        (
            "nl",
            "amsterdam|нидерланды|амстердам|netherlands",
            52.37,
            4.9
        ),
        ("de", "frankfurt|германия|франкфурт|germany", 50.1, 8.68),
        ("fi", "helsinki|финляндия|хельсинки|finland", 60.17, 24.94),
        ("se", "stockholm|швеция|стокгольм|sweden", 59.3, 18.1),
        ("fr", "paris|франция|париж|france", 48.86, 2.35),
        ("gb", "london|лондон|британия", 51.5, -0.12),
        ("us", "new york|нью-йорк|сша|usa", 40.7, -74.),
        ("jp", "tokyo|япония|токио", 35.7, 139.7),
        ("sg", "singapore|сингапур", 1.3, 103.8),
        ("pl", "warsaw|польша|варшава", 52.2, 21.),
        ("ru", "moscow|москва", 55.75, 37.62),
        ("tr", "istanbul|стамбул", 41., 29.),
        ("ca", "toronto|торонто", 43.65, -79.4),
        ("ch", "zurich|цюрих", 47.4, 8.5),
        ("at", "vienna|австрия", 48.2, 16.4),
        ("es", "madrid|мадрид", 40.4, -3.7),
        ("it", "milan|милан", 45.5, 9.2),
        ("ee", "tallinn|таллин", 59.4, 24.7),
        ("lv", "riga|рига", 57., 24.1),
        ("kz", "almaty|алматы", 43.2, 76.9)
    );
    (
        Image::load_from_svg_data(include_bytes!("../ui/globe.svg")).unwrap(),
        None,
    )
}
enum Msg {
    Earth(earth::View, earth::Frame),
    Disconnected,
    Action(SharedString, i32),
    Loaded(usize, Group, bool),
    Error(&'static str),
    Diagnostic(i32, String),
    Pong(String, Result<u128>),
    Started(Result<(core::Session, String)>),
    Geo(Point),
    Origin(Option<Point>),
    Exit(u16, Option<Point>),
    Address(u64, Option<std::net::IpAddr>),
    Stats(u16, Option<(u64, u64)>),
    Member(u16, usize),
}
struct State {
    s: Settings,
    tx: Sender<Msg>,
    collapsed: HashSet<usize>,
    pings: HashMap<String, String>,
    links: Vec<String>,
    session: Option<core::Session>,
    starting: bool,
    session_kill: bool,
    notice: Instant,
    last: Instant,
    journal: monitor::Journal,
    history: monitor::History,
    active: Option<String>,
    reveal_id: u64,
    hide_at: Option<Instant>,
    missed: bool,
    since: Instant,
    origin: Option<Point>,
    exit: Option<Point>,
    view: Option<earth::View>,
    drawing: bool,
    rotation: Point,
    member: usize,
    rows: std::rc::Rc<VecModel<Row>>,
    cache: HashMap<String, (Row, Option<Point>)>,
    polling: bool,
}
impl State {
    fn new(s: Settings, tx: Sender<Msg>) -> Self {
        let now = Instant::now();
        State {
            s,
            tx: tx.clone(),
            session: None,
            starting: false,
            session_kill: false,
            pings: HashMap::new(),
            links: vec![],
            collapsed: HashSet::new(),
            notice: now,
            last: now,
            since: now,
            journal: Default::default(),
            history: Default::default(),
            active: None,
            reveal_id: 0,
            hide_at: None,
            missed: false,
            origin: None,
            exit: None,
            view: None,
            drawing: false,
            rotation: (0., 0.),
            member: 0,
            rows: Default::default(),
            cache: HashMap::new(),
            polling: false,
        }
    }
    fn autosave(&mut self, w: &App, dir: &std::path::Path) -> Result<()> {
        let old_home = self.s.home.clone();
        self.s.tun = w.get_tun();
        self.s.fast = w.get_fast();
        self.s.auto = w.get_auto_refresh();
        self.s.service = w.get_service().into();
        self.s.home = w.get_location().into();
        self.s.auto_location = w.get_auto_location();
        if !self.s.auto_location {
            self.origin = None;
            self.exit = None;
        }
        self.s.policy = policy::Policy {
            kill: w.get_kill(),
            lan: w.get_lan(),
            only: w.get_only(),
            sniff: w.get_sniff(),
            ipv4: w.get_ipv4(),
            block: w.get_block().into(),
            direct: w.get_direct().into(),
            vpn: w.get_vpn().into(),
            mtu: w.get_mtu().into(),
        };
        save_to(&self.s, dir)?;
        self.validate(w);
        if self.s.home != old_home || !self.s.auto_location {
            self.draw(w);
        }
        Ok(())
    }
    fn validate(&self, w: &App) {
        let result = self.s.policy.apply(
            &mut serde_json::json!({"outbounds":[{}],"inbounds":[{}]}),
            self.s.tun,
        );
        let problem = if let Err(err) = result {
            err.to_string()
        } else if !self.s.home.is_empty() && coords(&self.s.home).is_none() {
            "Введите широту и долготу через запятую".into()
        } else {
            String::new()
        };
        w.set_problem(problem.into());
    }
    fn note(&mut self, w: &App, msg: &str) {
        self.notice = Instant::now();
        w.set_notice(msg.into());
    }
    fn error(&mut self, w: &App, msg: &str) {
        self.notice = Instant::now();
        w.set_notice(msg.into());
        self.journal.push(w, 3, msg);
    }
    fn selected(&self) -> &str {
        self.active.as_deref().unwrap_or(&self.s.selected)
    }
    fn hide_ip(&mut self, w: &App) {
        self.reveal_id = self.reveal_id.wrapping_add(1);
        self.hide_at = None;
        w.set_revealed_ip("".into());
    }
    fn expire_ip(&mut self, w: &App, now: Instant) {
        if self.hide_at.is_some_and(|end| now >= end) {
            self.hide_ip(w);
        }
    }
    fn toggle_ip(&mut self, w: &App) {
        if self.hide_at.is_some() || !w.get_live() {
            self.hide_ip(w);
            return;
        }
        let Some(n) = self
            .active
            .as_deref()
            .and_then(|link| link.lines().nth(self.member))
            .and_then(|l| core::node(l).ok())
        else {
            return;
        };
        self.hide_at = Some(Instant::now() + Duration::from_secs(10));
        if let Ok(ip) = n.host.parse::<std::net::IpAddr>() {
            w.set_revealed_ip(ip.to_string().into());
        } else {
            w.set_revealed_ip("…".into());
            let tx = self.tx.clone();
            let id = self.reveal_id;
            let ipv4 = self.s.policy.ipv4;
            thread::spawn(move || {
                use std::net::ToSocketAddrs;
                let ip = (n.host.as_str(), n.port)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut addrs| addrs.find(|a| !ipv4 || a.is_ipv4()))
                    .map(|a| a.ip());
                let _ = tx.send(Msg::Address(id, ip));
            });
        }
    }
    fn request_frame(&mut self, w: &App, view: earth::View) {
        self.drawing = true;
        let (home, dest, live, rotation) = view;
        if cfg!(test) {
            Self::show_frame(w, earth::render(home, dest, live, rotation));
            self.drawing = false;
            return;
        }
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Earth(view, earth::render(home, dest, live, rotation)));
        });
    }
    fn show_frame(w: &App, (big, small): earth::Frame) {
        w.set_earth(Image::from_rgb8(big));
        w.set_mini_earth(Image::from_rgb8(small));
    }
    fn draw(&mut self, w: &App) {
        let mut rows = vec![];
        self.links.clear();
        let q = w.get_query().to_lowercase();
        let home = coords(&self.s.home).or(self.origin);
        let mut dest = None;
        let mut chosen = Row::default();
        let selected = self.active.as_deref().unwrap_or(&self.s.selected);
        for (i, g) in self.s.groups.iter().enumerate() {
            let mut items = vec![];
            for link in &g.links {
                if !self.cache.contains_key(link) {
                    let Ok(n) = core::node(link) else { continue };
                    let (flag, pt) = place(&n.title);
                    let name = label::clean(&n.title);
                    let row = Row {
                        title: name.clone().into(),
                        runs: label::runs(&name),
                        sub: n.proto.into(),
                        flag,
                        ..Default::default()
                    };
                    self.cache.insert(link.clone(), (row, pt));
                }
                let (base, pt) = &self.cache[link];
                if link == selected {
                    chosen = base.clone();
                    dest = *pt;
                }
                if !q.is_empty()
                    && !base.title.to_lowercase().contains(&q)
                    && !base.sub.to_lowercase().contains(&q)
                {
                    continue;
                }
                items.push(Row {
                    idx: self.links.len() as _,
                    group: i as _,
                    selected: link == selected,
                    ping: self.pings.get(link).cloned().unwrap_or_default().into(),
                    ..base.clone()
                });
                self.links.push(link.clone());
            }
            if items.is_empty() && !q.is_empty() {
                continue;
            }
            let closed = self.collapsed.contains(&i) && q.is_empty();
            rows.push(Row {
                idx: -1,
                group: i as _,
                title: format!("  {}   {}", label::clean(&g.name), items.len()).into(),
                selected: closed,
                ..Default::default()
            });
            if !closed {
                rows.extend(items)
            }
        }
        self.rows.set_vec(rows);
        if w.get_chosen() != chosen.title {
            w.set_chosen_runs(chosen.runs);
            w.set_chosen(chosen.title);
        }
        w.set_ping(
            self.pings
                .get(self.selected())
                .map_or("-", String::as_str)
                .into(),
        );
        if self.session.is_some() {
            w.set_session_ping(w.get_ping());
        }
        w.set_live(self.session.is_some() && !w.get_locked());
        if !w.get_live() && self.hide_at.is_some() {
            self.hide_ip(w);
        }
        if dest.is_none() {
            // Auto and country entries can represent the same endpoint.
            let index = if w.get_live() { self.member } else { 0 };
            let endpoint = self
                .selected()
                .lines()
                .nth(index)
                .and_then(|l| l.split('#').next());
            dest = self
                .s
                .groups
                .iter()
                .flat_map(|g| &g.links)
                .filter(|l| l.lines().any(|addr| addr.split('#').next() == endpoint))
                .find_map(|l| self.cache.get(l).and_then(|(_, pt)| *pt));
        }
        if w.get_live() {
            dest = dest.or(self.exit);
        }
        let view = (home, dest, w.get_live(), self.rotation);
        if self.view != Some(view) {
            self.view = Some(view);
            if !self.drawing {
                self.request_frame(w, view);
            }
        }
    }
    fn load(&self, i: usize, mut g: Group, editing: bool) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let data = if g.source.starts_with("https://") {
                core::fetch(&g.source)
            } else {
                Ok(g.source.clone())
            };
            let stage = if data.is_err() {
                "Загрузка"
            } else {
                "Разбор"
            };
            let msg = match data.and_then(|d| core::parse(&d)) {
                Ok(v) => {
                    let _ = tx.send(Msg::Diagnostic(
                        1,
                        format!(
                            "Импорт за {} мс, серверов {}, ранее {}",
                            started.elapsed().as_millis(),
                            v.len(),
                            g.links.len()
                        ),
                    ));
                    g.links = v;
                    Msg::Loaded(i, g, editing)
                }
                Err(e) => {
                    // Network errors may include a private subscription URL.
                    let reason = match e.downcast_ref::<ureq::Error>() {
                        Some(ureq::Error::StatusCode(code)) => format!("HTTP {code}"),
                        Some(ureq::Error::Timeout(_)) => "таймаут".into(),
                        _ if stage == "Разбор" => e.to_string(),
                        _ => "проверьте HTTPS и доступность провайдера".into(),
                    };
                    let _ = tx.send(Msg::Diagnostic(
                        3,
                        format!(
                            "{stage} подписки за {} мс, {reason}",
                            started.elapsed().as_millis()
                        ),
                    ));
                    Msg::Error("Ошибка импорта. Проверьте HTTPS, VLESS или Trojan")
                }
            };
            let _ = tx.send(msg);
        });
    }
    fn scan(&self, links: Vec<String>) {
        for k in 0..links.len().min(6) {
            let tx = self.tx.clone();
            let fast = self.s.fast;
            let chunk = links.iter().skip(k).step_by(6).cloned().collect::<Vec<_>>();
            thread::spawn(move || {
                for link in chunk {
                    let p = core::ping(&link, fast);
                    let _ = tx.send(Msg::Pong(link, p));
                }
            });
        }
    }
    fn select_first(&mut self) {
        self.s.selected = self
            .s
            .groups
            .first()
            .and_then(|g| g.links.first())
            .cloned()
            .unwrap_or_default();
    }
    fn handle(&mut self, w: &App, m: Msg) -> Result<()> {
        let busy = self.session.is_some() || self.starting;
        match m {
            Msg::Earth(view, frame) => {
                self.drawing = false;
                if let Some(latest) = self.view {
                    if (latest.0, latest.1, latest.2) == (view.0, view.1, view.2) {
                        Self::show_frame(w, frame);
                    }
                    if latest != view {
                        self.request_frame(w, latest);
                    }
                }
                return Ok(());
            }
            Msg::Disconnected => {
                self.starting = false;
                w.set_stopping(false);
                self.journal.push(w, 1, "Процесс сеанса завершён");
                self.note(w, "Отключено");
                return Ok(());
            }
            Msg::Action(a, num) => {
                let i = num as usize;
                match a.as_str() {
                    "filter-log" => {
                        self.journal.filter(w);
                        return Ok(());
                    }
                    "clear-log" => {
                        self.journal.clear(w);
                        return Ok(());
                    }
                    "filter" => {
                        self.draw(w);
                        return Ok(());
                    }
                    "collapse" => {
                        if !self.collapsed.remove(&i) {
                            self.collapsed.insert(i);
                        }
                    }
                    "pick" => {
                        ensure!(!busy, "Сначала отключитесь");
                        if let Some(s) = self.links.get(i) {
                            self.rotation = (0., 0.);
                            self.s.selected = s.clone();
                        }
                    }
                    "edit" => {
                        let g = self.s.groups.get(i).cloned().unwrap_or_default();
                        w.set_alias(g.name.into());
                        w.set_source(g.source.into());
                        w.set_edit(if i >= self.s.groups.len() { -1 } else { num });
                    }
                    "submit" => {
                        ensure!(!busy, "Сначала отключитесь");
                        let name = w.get_alias().trim().to_string();
                        let source = w.get_source().trim().to_string();
                        ensure!(!name.is_empty() && !source.is_empty(), "Заполните оба поля");
                        self.load(
                            i,
                            Group {
                                name,
                                source,
                                links: vec![],
                            },
                            true,
                        );
                        w.set_edit(-2);
                        self.note(w, "Проверяю подписку…");
                    }
                    "remove" => {
                        ensure!(!busy, "Сначала отключитесь");
                        if i < self.s.groups.len() {
                            self.s.groups.remove(i);
                            self.cache.clear();
                            self.select_first();
                            self.collapsed.clear();
                        }
                        w.set_edit(-2);
                    }
                    "refresh" | "ping" => {
                        if let Some(g) = self.s.groups.get(i) {
                            if a == "ping" {
                                self.scan(g.links.clone());
                                self.note(w, "Проверяю TCP-задержку…");
                            } else {
                                self.load(i, g.clone(), false);
                                self.note(w, "Обновляю подписку…");
                            }
                        }
                    }
                    "geo" => {
                        ensure!(!busy, "Сначала отключитесь");
                        let tx = self.tx.clone();
                        thread::spawn(move || {
                            let _ = tx.send(match locate(false) {
                                Ok(pt) => Msg::Geo(pt),
                                _ => Msg::Error("Не удалось определить точку"),
                            });
                        });
                    }
                    "connect" => {
                        ensure!(!self.starting, "Xray запускается…");
                        if let Some(session) = self.session.take() {
                            let tx = self.tx.clone();
                            self.journal.push(
                                w,
                                1,
                                &format!(
                                    "Остановка сеанса, {} с, API {}",
                                    self.since.elapsed().as_secs(),
                                    session.api
                                ),
                            );
                            self.starting = true;
                            w.set_stopping(true);
                            thread::spawn(move || {
                                drop(session);
                                let _ = tx.send(Msg::Disconnected);
                            });
                            self.active = None;
                            w.set_locked(false);
                            w.set_up("-".into());
                            w.set_down("-".into());
                        } else if !self
                            .s
                            .groups
                            .iter()
                            .any(|g| g.links.contains(&self.s.selected))
                        {
                            w.set_edit(-1);
                            w.set_source("".into());
                            w.set_alias("".into());
                        } else {
                            self.s.policy.apply(
                                &mut serde_json::json!({"outbounds":[{}],"inbounds":[{}]}),
                                self.s.tun,
                            )?;
                            self.session_kill = self.s.policy.kill;
                            let link = self.s.selected.clone();
                            let node = core::node(&link)?;
                            self.starting = true;
                            w.set_starting(true);
                            self.since = Instant::now();
                            self.note(w, "Запускаю Xray…");
                            self.journal.push(w, 2, &format!(
                                "Запуск {}, {}, {} порт {}, Kill Switch={}, IPv4={}, sniffing={}",
                                if self.s.tun { "TUN" } else { "Proxy" }, label::clean(&node.title),
                                node.proto, node.port, self.s.policy.kill, self.s.policy.ipv4, self.s.policy.sniff));
                            let tun = self.s.tun;
                            let service = self.s.service.clone();
                            let policy = self.s.policy.clone();
                            let tx = self.tx.clone();
                            self.exit = None;
                            self.member = 0;
                            self.rotation = (0., 0.);
                            let auto = self.s.auto_location && self.s.home.trim().is_empty();
                            thread::spawn(move || {
                                if auto {
                                    let _ = tx.send(Msg::Origin(locate(false).ok()));
                                }
                                let result = core::start(&link, tun, &service, &policy)
                                    .map(|session| (session, link));
                                let _ = tx.send(Msg::Started(result));
                            });
                        }
                    }
                    _ => {}
                }
            }
            Msg::Loaded(i, g, editing) => {
                if editing {
                    ensure!(!busy, "Отключитесь для изменения подписки");
                }
                let first = g.links[0].clone();
                if i == usize::MAX {
                    self.s.groups.push(g);

                    self.s.selected = first;
                } else if let Some(old) = self.s.groups.get_mut(i) {
                    if !editing && old.source != g.source {
                        return Ok(());
                    }
                    if old.links.contains(&self.s.selected) && !g.links.contains(&self.s.selected) {
                        ensure!(!busy, "Обновление отложено до отключения");
                        self.s.selected = refreshed_selection(&self.s.selected, &g.links);
                    }
                    *old = g;
                }
                self.cache.clear();
                self.note(w, "Подписка обновлена");
                w.set_query("".into());
                w.set_source("".into());
            }
            Msg::Diagnostic(level, text) => {
                self.journal.push(w, level, &text);
                return Ok(());
            }
            Msg::Error(e) => bail_msg(e)?,
            Msg::Pong(link, p) => {
                if let Ok(n) = core::node(&link) {
                    let title = label::clean(&n.title);
                    self.journal.push(
                        w,
                        if p.is_ok() { 2 } else { 3 },
                        &format!(
                            "TCP   {title}   {}",
                            p.as_ref().map_or_else(
                                |e| format!("порт {}, {e:#}", n.port),
                                |v| format!("порт {}, {v} мс", n.port)
                            )
                        ),
                    );
                }
                let ping = p.map_or("-".into(), |x| format!("{x} мс"));
                if self.selected() == link {
                    w.set_ping(ping.clone().into());
                    if self.session.is_some() {
                        w.set_session_ping(w.get_ping());
                    }
                }
                for idx in 0..self.rows.row_count() {
                    if let Some(mut row) = self.rows.row_data(idx)
                        && row.idx >= 0
                        && self.links.get(row.idx as usize) == Some(&link)
                    {
                        row.ping = ping.clone().into();
                        self.rows.set_row_data(idx, row);
                    }
                }
                self.pings.insert(link, ping);
                return Ok(());
            }
            Msg::Address(id, ip) => {
                if self.reveal_id == id
                    && self.hide_at.is_some_and(|end| Instant::now() < end)
                    && w.get_live()
                {
                    w.set_revealed_ip(
                        ip.map_or_else(|| "IP недоступен".to_owned(), |addr| addr.to_string())
                            .into(),
                    );
                }
                return Ok(());
            }
            Msg::Origin(point) => {
                if self.s.auto_location {
                    self.origin = point.or(self.origin);
                    if point.is_none() {
                        self.journal.push(
                            w,
                            3,
                            "Геолокация недоступна. Укажите координаты в настройках",
                        );
                    }
                    self.draw(w);
                }
                return Ok(());
            }
            Msg::Exit(api, point) => {
                if self.s.auto_location && self.session.as_ref().map(|s| s.api) == Some(api) {
                    self.exit = point;
                    if point.is_none() {
                        self.journal
                            .push(w, 3, "Не удалось определить точку выхода VPN");
                    }
                    self.draw(w);
                }
                return Ok(());
            }
            Msg::Geo((lat, lon)) => {
                w.set_location(format!("{lat}, {lon}").into());
                self.autosave(w, &path())?;
                self.note(w, "Координаты сохранены");
                return Ok(());
            }
            Msg::Started(r) => {
                self.starting = false;
                w.set_starting(false);
                let (session, link) = r.map_err(|e| {
                    anyhow::anyhow!(
                        "Сбой запуска через {} мс, {e:#}",
                        self.since.elapsed().as_millis()
                    )
                })?;
                let node = core::node(&link)?;
                let name = label::clean(&node.title);
                self.hide_ip(w);
                self.journal.push(
                    w,
                    2,
                    &format!(
                        "Xray готов за {} мс, API 127.0.0.1:{}, {}",
                        self.since.elapsed().as_millis(),
                        session.api,
                        if self.s.tun {
                            "TUN"
                        } else {
                            "HTTP 10809, SOCKS 10808"
                        }
                    ),
                );
                if self.s.auto_location && self.view.is_some_and(|(_, dest, _, _)| dest.is_none()) {
                    let api = session.api;
                    let proxy = !self.s.tun;
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        let _ = tx.send(Msg::Exit(api, locate(proxy).ok()));
                    });
                }
                self.session = Some(session);
                self.since = Instant::now();
                self.last = self.since;
                self.missed = false;
                self.history.reset(w);
                self.active = Some(link.clone());
                w.set_session_mode(if self.s.tun { "TUN" } else { "Proxy" }.into());
                w.set_session_server(name.clone().into());
                w.set_session_proto(node.proto.into());

                self.scan(vec![link]);
            }
            Msg::Member(api, index) => {
                if self.session.as_ref().map(|s| s.api) == Some(api)
                    && self.member != index
                    && let Some(link) = self.selected().lines().nth(index)
                {
                    let node = core::node(link)?;
                    self.member = index;
                    self.hide_ip(w);
                    w.set_session_proto(node.proto.clone().into());
                    self.journal.push(
                        w,
                        2,
                        &format!("Балансировщик выбрал адрес №{}, {}", index + 1, node.proto),
                    );
                    self.draw(w);
                }
                return Ok(());
            }
            Msg::Stats(api, v) => {
                self.polling = false;
                if self.session.as_ref().map(|s| s.api) != Some(api) || w.get_locked() {
                    return Ok(());
                }
                if let Some((d, u)) = v {
                    if self.missed {
                        self.journal.push(w, 2, "Счётчики Xray снова доступны");
                    }
                    self.missed = false;
                    self.history.update(
                        w,
                        self.since.elapsed().as_secs(),
                        self.last.elapsed().as_secs_f64(),
                        [d, u],
                    );
                    self.last = Instant::now();
                } else if !self.missed {
                    self.missed = true;
                    self.journal.push(w, 3, "Не удалось получить счётчики Xray");
                    w.set_down("-".into());
                    w.set_up("-".into());
                }
                return Ok(());
            }
        }
        self.draw(w);
        save(&self.s)
    }
}
fn bail_msg(s: &str) -> Result<()> {
    anyhow::bail!("{s}")
}
fn main() -> Result<()> {
    #[cfg(not(target_os = "android"))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(supervisor::ARG)) {
        supervisor::run();
        return Ok(());
    }
    #[cfg(not(target_os = "android"))]
    if let Some(arg) = std::env::args_os().nth(1)
        && matches!(arg.to_str(), Some("cli" | "--probe" | "--help" | "-h"))
    {
        return cli::run(
            &std::env::args()
                .skip(if arg == "cli" { 2 } else { 1 })
                .collect::<Vec<_>>(),
        );
    }
    let w = App::new()?;
    let (tx, rx) = channel();
    let file = profile_file();
    let s: Settings = if file.exists() {
        serde_json::from_slice(&fs::read(file)?)?
    } else {
        Settings::default()
    };
    let mut s = s;
    pool::migrate(&mut s);
    if cfg!(target_os = "android") {
        s.tun = true;
        w.set_mobile(true);
    }
    w.set_tun(s.tun);
    w.set_auto_refresh(s.auto);
    w.set_fast(s.fast);
    w.set_kill(s.policy.kill);
    w.set_lan(s.policy.lan);
    w.set_only(s.policy.only);
    w.set_sniff(s.policy.sniff);
    w.set_ipv4(s.policy.ipv4);
    w.set_block(s.policy.block.clone().into());
    w.set_vpn(s.policy.vpn.clone().into());
    w.set_direct(s.policy.direct.clone().into());
    w.set_mtu(s.policy.mtu.clone().into());
    w.set_mac(cfg!(target_os = "macos"));
    w.set_service(s.service.clone().into());
    w.set_location(s.home.clone().into());
    w.set_auto_location(s.auto_location);

    let mut st = State::new(s, tx.clone());
    st.journal.push(
        &w,
        1,
        &format!(
            "Anemone {}, {} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
    st.journal.push(
        &w,
        1,
        &format!(
            "Подписок загружено - {}. Серверов - {}",
            st.s.groups.len(),
            st.s.groups.iter().map(|g| g.links.len()).sum::<usize>()
        ),
    );
    if st.s.auto_location && st.s.home.trim().is_empty() {
        let sender = tx.clone();
        thread::spawn(move || {
            let _ = sender.send(Msg::Origin(locate(false).ok()));
        });
    }
    let now = Instant::now();
    if !st.s.groups.iter().any(|g| g.links.contains(&st.s.selected)) {
        st.select_first();
    }
    w.set_rows(st.rows.clone().into());
    st.draw(&w);
    st.validate(&w);
    let state = std::rc::Rc::new(std::cell::RefCell::new(st));
    let shared = state.clone();
    let weak = w.as_weak();
    w.on_autosave(move || {
        if let Some(w) = weak.upgrade() {
            let mut st = shared.borrow_mut();
            if let Err(e) = st.autosave(&w, &path()) {
                st.error(&w, &format!("Ошибка сохранения - {e}"));
            }
        }
    });
    let weak = w.as_weak();
    let shared = state.clone();
    w.on_toggle_ip(move || {
        if let Some(w) = weak.upgrade() {
            shared.borrow_mut().toggle_ip(&w)
        }
    });
    let weak = w.as_weak();
    let shared = state.clone();
    let hide = move || {
        if let Some(w) = weak.upgrade()
            && !w.get_revealed_ip().is_empty()
        {
            shared.borrow_mut().hide_ip(&w);
        }
    };
    #[cfg(target_os = "android")]
    android::on_background(hide);
    #[cfg(not(target_os = "android"))]
    {
        use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
        w.window().on_winit_window_event(move |_, event| {
            if matches!(
                event,
                WindowEvent::Focused(false) | WindowEvent::Occluded(true)
            ) {
                hide();
            }
            EventResult::Propagate
        });
    }
    let weak = w.as_weak();
    let shared = state.clone();
    let globe = state.clone();
    let window = w.as_weak();
    w.on_rotate(move |dx, dy| {
        let mut st = globe.borrow_mut();
        let Some(mut view) = st.view else { return };
        st.rotation = if dx == 0. && dy == 0. {
            (0., 0.)
        } else {
            (
                (st.rotation.0 + dy).clamp(-170., 170.),
                (st.rotation.1 - dx) % 360.,
            )
        };
        view.3 = st.rotation;
        st.view = Some(view);
        if !st.drawing {
            st.request_frame(&window.unwrap(), view);
        }
    });
    w.on_action(move |a, i| {
        let event = Msg::Action(a, i);
        if let Ok(mut st) = shared.try_borrow_mut()
            && let Some(w) = weak.upgrade()
        {
            if let Err(e) = st.handle(&w, event) {
                st.error(&w, &e.to_string());
            }
        } else {
            let _ = tx.send(event);
        }
    });
    let weak = w.as_weak();
    let cleanup = state.clone();
    let timer = slint::Timer::default();
    let mut hour = now;
    let mut second = now;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            let Some(w) = weak.upgrade() else { return };
            let st = &mut *state.borrow_mut();
            st.journal.drain_core(&w);
            st.expire_ip(&w, Instant::now());
            for msg in rx.try_iter().take(12) {
                if let Err(e) = st.handle(&w, msg) {
                    st.error(&w, &e.to_string());
                }
            }
            if st.notice.elapsed().as_secs() > 4 && !w.get_notice().is_empty() {
                w.set_notice("".into())
            }
            if hour.elapsed().as_secs() >= 3600 {
                hour = Instant::now();
                if st.s.auto && !w.get_locked() {
                    for (i, g) in st.s.groups.iter().enumerate() {
                        if g.source.starts_with("https://") {
                            st.load(i, g.clone(), false)
                        }
                    }
                }
            }
            if second.elapsed().as_secs() >= 1 {
                second = Instant::now();
                if let Some(s) = &mut st.session
                    && !w.get_locked()
                {
                    if s.ended() {
                        if st.session_kill {
                            w.set_locked(true);
                            st.error(&w, "Xray остановлен. Kill Switch удерживает блокировку");
                        } else {
                            st.active = None;
                            st.session = None;
                            st.error(&w, "Xray остановлен");
                        }
                        w.set_up("-".into());
                        w.set_down("-".into());
                        st.draw(&w);
                    } else if !st.polling {
                        st.polling = true;
                        let api = s.api;
                        let tx = st.tx.clone();
                        let pool = st.active.as_ref().is_some_and(|l| l.contains('\n'));
                        thread::spawn(move || {
                            let _ = tx.send(Msg::Stats(api, core::stats(api)));
                            if pool && let Some(index) = core::chosen(api) {
                                let _ = tx.send(Msg::Member(api, index));
                            }
                        });
                    }
                }
            }
        },
    );
    if let Some(file) = std::env::var_os("ANEMONE_SNAPSHOT") {
        if let Ok(page) = std::env::var("ANEMONE_PAGE") {
            w.set_page(page.parse()?);
        }
        w.show()?;
        if std::env::var_os("ANEMONE_PHONE").is_some() {
            w.set_mobile(true);
            w.window().set_size(slint::LogicalSize::new(390., 844.));
        }
        let weak = w.as_weak();
        let ready = std::rc::Rc::new(std::cell::Cell::new(false));
        let armed = ready.clone();
        let dest = file.clone();
        let gpu = w
            .window()
            .set_rendering_notifier(move |phase, _| {
                if matches!(phase, slint::RenderingState::AfterRendering) && armed.replace(false) {
                    write_snapshot(&weak.unwrap(), &dest);
                }
            })
            .is_ok();
        let weak = w.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            let w = weak.unwrap();
            if gpu {
                ready.set(true);
                w.window().request_redraw();
            } else {
                write_snapshot(&w, &file);
            }
        });
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn anemone_style_window();
        }
        w.show()?;
        slint::Timer::single_shot(Duration::from_millis(50), || unsafe {
            anemone_style_window()
        });
    }
    let result = w.run();
    timer.stop();
    drop(timer);
    // Explicitly drop the session while the main process is still alive.
    // The worker also receives EOF if the OS kills the UI without running Drop.
    drop(cleanup.borrow_mut().session.take());
    result?;
    Ok(())
}

#[test]
#[ignore = "render local profile previews without packaging"]
fn previews() {
    let win = headless_window();
    let w = App::new().unwrap();
    let settings: Settings = serde_json::from_slice(&fs::read(profile_file()).unwrap()).unwrap();
    assert!(!settings.groups.is_empty(), "No subscriptions to preview");
    let mut state = State::new(settings, channel().0);
    w.set_mac(true);
    w.set_rows(state.rows.clone().into());
    state.draw(&w);
    if std::env::var_os("ANEMONE_FIXTURES").is_some() {
        for (i, link) in state.links.iter().enumerate() {
            state
                .pings
                .insert(link.clone(), format!("{} мс", [7, 21, 186, 1042][i % 4]));
        }
        state.draw(&w);
        state.journal.push(&w, 1, "Приложение запущено");
        state.journal.push(&w, 3, "TCP   Авто №1   Нет ответа");
        state
            .journal
            .push(&w, 2, "Xray готов за 142 мс, HTTP 10809, SOCKS 10808");
        state.journal.push(&w, 2, "TCP   Великобритания   97 мс");
        state.history.reset(&w);
        let mut totals = [0, 0];
        for i in 1..=90 {
            totals[0] += ((i as f64 / 4.).sin().abs() * 1500000.) as u64 + (i * 105431) % 650000;
            totals[1] += (i * 128293) % 800000;
            state.history.update(&w, i, 1., totals);
        }
        w.set_session_server("Великобритания".into());
        w.set_session_mode("Proxy".into());
        w.set_session_proto("VLESS XHTTP REALITY".into());
        w.set_session_ping("97 мс".into());
        w.set_down("-".into());
        w.set_up("-".into());
    }
    w.show().unwrap();
    fs::create_dir_all("target/previews").unwrap();
    let globe = earth::render(None, None, false, (0., 0.)).0;
    let mut enc = png::Encoder::new(
        fs::File::create("target/previews/Earth.png").unwrap(),
        globe.width(),
        globe.height(),
    );
    enc.set_color(png::ColorType::Rgb);
    enc.write_header()
        .unwrap()
        .write_image_data(globe.as_bytes())
        .unwrap();
    for (file, width, height, page) in [
        ("servers", 1180, 780, 0),
        ("settings", 1180, 780, 3),
        ("stats", 1180, 780, 1),
        ("logs", 1180, 780, 2),
        ("mobile-stats", 390, 844, 1),
        ("mobile-logs", 390, 844, 2),
        ("narrow", 820, 640, 0),
        ("mobile", 390, 844, 0),
        ("compact", 330, 620, 3),
        ("private", 1180, 780, 0),
        ("revealed", 1180, 780, 0),
        ("ipv6-desktop", 1180, 780, 0),
        ("reveal-mobile", 330, 620, 0),
        ("ipv6", 330, 620, 0),
        ("subscription", 820, 640, 0),
        ("subscription-edit", 330, 620, 0),
    ] {
        win.set_size(slint::PhysicalSize::new(width, height));
        w.set_page(page);
        w.set_mobile(width < 820);
        if matches!(
            file,
            "private" | "revealed" | "reveal-mobile" | "ipv6" | "ipv6-desktop"
        ) {
            if std::env::var_os("ANEMONE_FIXTURES").is_some() {
                State::show_frame(
                    &w,
                    earth::render(Some((55.75, 37.62)), Some((60.17, 24.94)), true, (0., 0.)),
                );
            }
            w.set_live(true);
            w.set_revealed_ip(
                match file {
                    "private" => "",
                    "ipv6" | "ipv6-desktop" => "2001:0db8:ffff:ffff:ffff:ffff:ffff:ffff",
                    _ => "192.0.2.123",
                }
                .into(),
            );
        }
        if file.starts_with("subscription") {
            w.set_edit(if file == "subscription" { -1 } else { 0 });
            if file == "subscription-edit" {
                w.set_alias("Example".into());
                w.set_source("https://example.org/subscribe?token=sample&device=phone".into());
            }
        }
        w.set_mac(width > 820);
        let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        assert!(win.draw_if_needed(|r| {
            r.render(buf.make_mut_slice(), width as usize);
        }));
        let mut enc = png::Encoder::new(
            fs::File::create(format!("target/previews/{file}.png")).unwrap(),
            width,
            height,
        );
        enc.set_color(png::ColorType::Rgb);
        enc.write_header()
            .unwrap()
            .write_image_data(buf.as_bytes())
            .unwrap();
    }
}

#[cfg(test)]
fn headless_window() -> std::rc::Rc<slint::platform::software_renderer::MinimalSoftwareWindow> {
    use slint::platform::{
        self,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };
    use std::rc::Rc;
    struct Headless(Rc<MinimalSoftwareWindow>);
    impl platform::Platform for Headless {
        fn clipboard_text(&self, _: platform::Clipboard) -> Option<String> {
            Some(TEST_ADDRESS.into())
        }
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    platform::set_platform(Box::new(Headless(win.clone()))).unwrap();

    win
}

#[test]
fn autosave_interactions() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let win = headless_window();
    let w = App::new().unwrap();
    let dir = std::env::temp_dir().join(format!("anemone-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dest = dir.clone();
    let state = std::cell::RefCell::new(State::new(Settings::default(), channel().0));
    let weak = w.as_weak();
    w.on_autosave(move || state.borrow_mut().autosave(&weak.unwrap(), &dest).unwrap());
    w.set_page(3);
    w.set_mac(true);
    w.show().unwrap();
    win.set_size(slint::PhysicalSize::new(1180, 780));
    let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1180, 780);
    win.draw_if_needed(|r| {
        r.render(buf.make_mut_slice(), 1180);
    });
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let read = || {
        serde_json::from_slice::<Settings>(&fs::read(dir.join("profile.json")).unwrap()).unwrap()
    };
    click(300., 128.);
    assert!(read().policy.kill);
    click(300., 128.);
    assert!(!read().policy.kill);
    click(72., 436.);
    for text in ["a", "b"] {
        w.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        w.window()
            .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        assert_eq!(read().policy.vpn, w.get_vpn().as_str());
    }
    assert_eq!(read().policy.vpn, "ab");
    fs::remove_file(dir.join("profile.json")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn clean_labels() {
    assert_eq!(label::clean("🇪🇺 / ⚡️ · Авто — 1"), "🇪🇺 ⚡️ Авто - 1");
}

#[test]
fn journal_search_and_samples() {
    use slint::Model;
    let _win = headless_window();
    let w = App::new().unwrap();
    let mut log = monitor::Journal::default();
    log.push(&w, 2, "Проверка TCP");
    log.push(&w, 3, "Ошибка сети");
    w.set_log_query("tcp".into());
    log.filter(&w);
    assert_eq!(w.get_events().row_count(), 1);
    w.set_log_level(3);
    log.filter(&w);
    assert_eq!(w.get_events().row_count(), 0);
    w.set_log_query("".into());
    log.filter(&w);
    assert_eq!(w.get_events().row_data(0).unwrap().message, "Ошибка сети");
    monitor::capture(std::io::Cursor::new(b"Xray started".to_vec()))
        .join()
        .unwrap();
    log.drain_core(&w);
    w.set_log_level(4);
    log.filter(&w);
    assert_eq!(w.get_events().row_count(), 1);
    assert_eq!(w.get_events().row_data(0).unwrap().message, "Xray started");
    log.clear(&w);
    assert_eq!(w.get_events().row_count(), 0);
    w.set_log_level(0);
    log.filter(&w);
    assert_eq!(w.get_events().row_count(), 2);
    log.clear(&w);
    assert_eq!(w.get_events().row_count(), 0);
    let mut history = monitor::History::default();
    history.reset(&w);
    history.update(&w, 1, 1., [1024, 512]);
    assert_eq!(w.get_samples().row_data(59).unwrap().tx, 0.5);
    history.update(&w, 62, 61., [1024, 512]);
    assert_eq!(w.get_samples().row_data(0).unwrap().rx, 0.);
    assert_eq!(w.get_traffic().row_data(0).unwrap().peak, "1.0 КБ/с");
}

#[test]
fn ip_visibility_is_session_only() {
    let _win = headless_window();
    let w = App::new().unwrap();
    let mut state = State::new(Settings::default(), channel().0);
    state.active = Some("vless://key@192.0.2.10:443#Test".into());
    state.toggle_ip(&w);
    assert!(w.get_revealed_ip().is_empty());
    w.set_live(true);
    state.toggle_ip(&w);
    assert_eq!(w.get_revealed_ip(), "192.0.2.10");
    let deadline = state.hide_at.unwrap();
    state.expire_ip(&w, deadline);
    assert!(w.get_revealed_ip().is_empty());
    state.toggle_ip(&w);
    let id = state.reveal_id;
    state.toggle_ip(&w);
    state
        .handle(&w, Msg::Address(id, Some("192.0.2.11".parse().unwrap())))
        .unwrap();
    assert!(w.get_revealed_ip().is_empty());
    state.toggle_ip(&w);
    state.draw(&w);
    assert!(!w.get_live() && w.get_revealed_ip().is_empty());
}

fn write_snapshot(w: &App, file: &std::ffi::OsStr) {
    let mut img = w.window().take_snapshot().unwrap();
    for p in img.make_mut_slice() {
        if p.a == 0 {
            p.a = 255;
        }
    }
    let mut enc = png::Encoder::new(fs::File::create(file).unwrap(), img.width(), img.height());
    enc.set_color(png::ColorType::Rgba);
    enc.write_header()
        .unwrap()
        .write_image_data(img.as_bytes())
        .unwrap();
    slint::quit_event_loop().unwrap();
}

#[test]
fn globe_auto_endpoint() {
    let _win = headless_window();
    let w = App::new().unwrap();
    let mut s = Settings::default();
    let link = "vless://key@example.org:443";
    s.selected = format!("{link}#🇪🇺 Авто №1");
    s.groups.push(Group {
        links: vec![s.selected.clone(), format!("{link}#🇫🇮 Финляндия")],
        ..Default::default()
    });
    let mut state = State::new(s, channel().0);
    state.handle(&w, Msg::Origin(Some((55.75, 37.62)))).unwrap();
    assert_eq!(
        state.view,
        Some((Some((55.75, 37.62)), Some((60.17, 24.94)), false, (0., 0.)))
    );
}

#[test]
#[ignore = "uses external IP geolocation"]
fn geo_lookup() {
    assert!(locate(false).is_ok());
}

#[test]
fn globe_drag() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let win = headless_window();
    let w = App::new().unwrap();
    let movement = std::rc::Rc::new(std::cell::Cell::new((0., 0.)));
    let out = movement.clone();
    w.on_rotate(move |x, y| out.set((x, y)));
    w.show().unwrap();
    win.set_size(slint::PhysicalSize::new(1180, 780));
    let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1180, 780);
    win.draw_if_needed(|r| {
        r.render(buf.make_mut_slice(), 1180);
    });
    let button = PointerEventButton::Left;
    w.window().dispatch_event(WindowEvent::PointerPressed {
        position: slint::LogicalPosition::new(730., 300.),
        button,
    });
    let position = slint::LogicalPosition::new(790., 330.);
    w.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    w.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    assert!(movement.get().0 > 10. && movement.get().1 > 5.);
}

#[cfg(test)]
const TEST_ADDRESS: &str =
    "https://example.org/subscribe?token=a+b%20c&test=длинный-адрес-1234567890#node";

#[test]
fn subscription_paste_and_metrics() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let win = headless_window();
    let w = App::new().unwrap();
    w.show().unwrap();
    win.set_size(slint::PhysicalSize::new(820, 640));
    let render = || {
        let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(820, 640);
        assert!(win.draw_if_needed(|r| {
            r.render(buf.make_mut_slice(), 820);
        }));
        buf
    };
    w.set_edit(-1);
    render();
    let position = slint::LogicalPosition::new(536., 316.);
    let button = PointerEventButton::Left;
    w.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    w.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    assert_eq!(w.get_source().as_str(), TEST_ADDRESS);
    w.set_edit(-2);
    w.set_down("42 МБ/с".into());
    let before = render();
    w.set_ping("1000 мс".into());
    w.set_up("999.9 КБ/с".into());
    let after = render();
    // Middle third of the 408 px dock, centred in the map.
    assert_ne!(before.as_slice(), after.as_slice());
    for y in 432..480 {
        let span = y * 820 + 470..y * 820 + 592;
        assert_eq!(&before.as_slice()[span.clone()], &after.as_slice()[span]);
    }
}
