use crate::{Group, Settings, core, profile_file, refreshed_selection, save, supervisor};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs, io, thread,
    time::{Duration, Instant},
};

const HELP: &str = "anemone cli list | status | disconnect
anemone cli add ИМЯ                  HTTPS, VLESS или Trojan из stdin
anemone cli refresh [ГРУППА] | remove ГРУППА
anemone cli select ГРУППА.УЗЕЛ
anemone cli ping|check [ГРУППА.УЗЕЛ|all]
anemone cli connect [ГРУППА.УЗЕЛ] [proxy|tun|local]
anemone --probe                     VLESS или Trojan из stdin
Номера с единицы. Без номера используется выбранный узел. Ctrl+C завершает сеанс.";

fn input() -> Result<String> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    ensure!(!line.trim().is_empty(), "Пустая ссылка");
    Ok(line.trim().into())
}

fn check(link: &str) -> Result<()> {
    let session = supervisor::local(link, None)?;
    let proxy = ureq::Proxy::new(&format!("http://127.0.0.1:{}", session.http))?;
    let response = ureq::Agent::config_builder()
        .proxy(Some(proxy))
        .timeout_global(Some(Duration::from_secs(15)))
        .max_redirects(0)
        .build()
        .new_agent()
        .get("https://www.gstatic.com/generate_204")
        .call()?;
    println!("HTTP {}", response.status());
    ensure!(response.status().as_u16() == 204);
    Ok(())
}

fn index(n: &str) -> Result<usize> {
    n.parse::<usize>()?.checked_sub(1).context("Нумерация с 1")
}

fn server<'a>(s: &'a Settings, id: Option<&str>) -> Result<&'a str> {
    if let Some(id) = id {
        let (g, n) = id
            .split_once('.')
            .context("Укажите группу и узел, например 1.2")?;
        let group = s.groups.get(index(g)?).context("Нет группы")?;
        return Ok(group.links.get(index(n)?).context("Нет узла")?);
    }
    ensure!(
        s.groups.iter().any(|g| g.links.contains(&s.selected)),
        "Сервер не выбран"
    );
    Ok(&s.selected)
}

fn load(source: &str) -> Result<Vec<String>> {
    if source.starts_with("https://") {
        let data = core::fetch(source).map_err(|e| match e.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::StatusCode(code)) => anyhow::anyhow!("HTTP {code}"),
            Some(ureq::Error::Timeout(_)) => anyhow::anyhow!("Таймаут HTTPS"),
            _ => anyhow::anyhow!("Ошибка загрузки подписки"),
        })?;
        core::parse(&data)
    } else {
        core::parse(source)
    }
}

pub fn run(args: &[String]) -> Result<()> {
    if args == ["--probe"] {
        return check(&input()?);
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            return Ok(());
        }
        ["status"] => {
            println!(
                "{}",
                if supervisor::active()? {
                    "Сеанс занят"
                } else {
                    "Отключено"
                }
            );
            return Ok(());
        }
        ["disconnect"] => return supervisor::disconnect(),
        _ => {}
    }
    let file = profile_file();
    let before = if file.try_exists()? {
        fs::read(&file)?
    } else {
        vec![]
    };
    let mut s: Settings = if before.is_empty() {
        Settings::default()
    } else {
        serde_json::from_slice(&before)?
    };
    crate::pool::migrate(&mut s);
    match args.as_slice() {
        ["list"] => {
            for (i, g) in s.groups.iter().enumerate() {
                println!("{}. {}", i + 1, crate::label::clean(&g.name));
                for (j, l) in g.links.iter().enumerate() {
                    let n = core::node(l)?;
                    println!(
                        "{} {}.{}  {}  {}, порт {}",
                        if l == &s.selected { "*" } else { " " },
                        i + 1,
                        j + 1,
                        crate::label::clean(&n.title),
                        n.proto,
                        n.port
                    );
                }
            }
            return Ok(());
        }
        ["add", name] => {
            ensure!(!name.trim().is_empty(), "Пустое название");
            let source = input()?;
            let links = load(&source)?;
            if s.selected.is_empty() {
                s.selected = links[0].clone();
            }
            s.groups.push(Group {
                name: name.to_string(),
                source,
                links,
            });
        }
        ["refresh"] | ["refresh", _] => {
            let only = args.get(1).map(|id| index(id)).transpose()?;
            ensure!(only.is_none_or(|i| i < s.groups.len()), "Нет группы");
            for (i, g) in s.groups.iter_mut().enumerate() {
                if only.is_some_and(|id| id != i) || !g.source.starts_with("https://") {
                    continue;
                }
                let links = load(&g.source).with_context(|| format!("Подписка {}", i + 1))?;
                if g.links.contains(&s.selected) && !links.contains(&s.selected) {
                    s.selected = refreshed_selection(&s.selected, &links);
                }
                println!(
                    "{}, {} → {}, изменено {}",
                    i + 1,
                    g.links.len(),
                    links.len(),
                    links != g.links
                );
                g.links = links;
            }
        }
        ["remove", id] => {
            let i = index(id)?;
            ensure!(i < s.groups.len(), "Нет группы");
            if s.groups.remove(i).links.contains(&s.selected) {
                s.selected = s
                    .groups
                    .iter()
                    .flat_map(|g| &g.links)
                    .next()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        ["select", id] => s.selected = server(&s, Some(id))?.into(),
        ["check" | "ping"] | ["check" | "ping", _] => {
            let test = |link: &str| -> Result<()> {
                if args[0] == "ping" {
                    println!("TCP {} мс", core::ping(link, s.fast)?);
                    Ok(())
                } else {
                    check(link)
                }
            };
            if args.get(1) != Some(&"all") {
                return test(server(&s, args.get(1).copied())?);
            }
            let mut failed = 0;
            for (i, g) in s.groups.iter().enumerate() {
                for (j, l) in g.links.iter().enumerate() {
                    println!(
                        "{}.{} {}",
                        i + 1,
                        j + 1,
                        crate::label::clean(&core::node(l)?.title)
                    );
                    if let Err(e) = test(l) {
                        failed += 1;
                        eprintln!("{e:#}");
                    }
                }
            }
            ensure!(failed == 0, "Ошибок {failed}");
            return Ok(());
        }
        ["connect", rest @ ..] => {
            let (id, tun) = match rest {
                [ids @ .., "tun"] => (ids, true),
                [ids @ .., "proxy" | "local"] => (ids, false),
                _ => (rest, s.tun),
            };
            ensure!(id.len() <= 1, "{HELP}");
            let link = server(&s, id.first().copied())?;
            let node = core::node(link)?;
            let local = rest.last() == Some(&"local");
            let mut session = if local {
                supervisor::local(link, Some(&s.policy))?
            } else {
                supervisor::connect_cli(link, tun, &s.service, &s.policy)?
            };
            let mode = if local {
                format!("127.0.0.1, HTTP {}, SOCKS {}", session.http, session.socks)
            } else if tun {
                "TUN".into()
            } else {
                "Proxy".into()
            };
            println!(
                "Xray готов, {}, {}, {mode}, API {}",
                crate::label::clean(&node.title),
                node.proto,
                session.api
            );
            let mut last = Instant::now();
            let mut member = None;
            loop {
                thread::sleep(Duration::from_millis(250));
                if session.ended() {
                    if s.policy.kill && supervisor::active()? {
                        eprintln!(
                            "Kill Switch активен. Для снятия выполните anemone cli disconnect"
                        );
                        while supervisor::active()? {
                            thread::sleep(Duration::from_millis(250));
                        }
                    }
                    return Ok(());
                }
                if last.elapsed().as_secs() >= 5 {
                    if link.contains('\n')
                        && let Some(i) = core::chosen(session.api)
                        && member != Some(i)
                    {
                        println!("Авто, адрес №{}", i + 1);
                        member = Some(i);
                    }
                    if let Some((down, up)) = core::stats(session.api) {
                        println!("RX {down} B, TX {up} B");
                    }
                    last = Instant::now();
                }
            }
        }
        _ => bail!("{HELP}"),
    }
    ensure!(
        profile_file() == file
            && (!file.try_exists()? && before.is_empty() || fs::read(&file)? == before),
        "Профиль изменился. Повторите команду"
    );
    save(&s)?;
    println!("Профиль сохранён");
    Ok(())
}

#[test]
fn explicit_selection() {
    let mut s = Settings::default();
    s.groups.push(Group {
        links: vec!["one".into(), "two".into()],
        ..Default::default()
    });
    assert!(server(&s, None).is_err());
    assert_eq!(server(&s, Some("1.2")).unwrap(), "two");
    assert!(server(&s, Some("auto")).is_err());
    assert!(server(&s, Some("0.2")).is_err());
    assert!(server(&s, Some("1.3")).is_err());
}
