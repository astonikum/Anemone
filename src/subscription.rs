// Import only supported proxy and transport fields. Local listeners, DNS and routing stay under Anemone's control.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use url::Url;

pub fn profiles(data: &str) -> Result<Vec<String>> {
    let data: Value = serde_json::from_str(data)?;
    let profiles = data
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(&data));
    let mut links = Vec::new();
    let mut count = 0;
    for profile in profiles {
        let name = profile["remarks"].as_str().unwrap_or("Xray");
        let Some(outs) = profile["outbounds"].as_array() else {
            continue;
        };
        let mut pool = Vec::new();
        for out in outs {
            if count >= 500 {
                break;
            }
            let title = if pool.is_empty() {
                name.to_owned()
            } else {
                format!("{name} · {}", out["tag"].as_str().unwrap_or("VLESS"))
            };
            let Ok(link) = share_link(out, &title) else {
                continue;
            };
            pool.push(link);
            count += 1;
        }
        if !pool.is_empty() {
            links.push(pool.join("\n"));
        }
    }
    ensure!(
        !links.is_empty(),
        "Нет поддерживаемых профилей VLESS или Trojan"
    );

    Ok(links)
}

fn share_link(out: &Value, title: &str) -> Result<String> {
    let settings = &out["settings"];
    let protocol = out["protocol"].as_str().context("protocol")?;
    let (server, user, key) = match protocol {
        "vless" => {
            let server = if settings["address"].is_string() {
                settings
            } else {
                &settings["vnext"][0]
            };
            let user = if server["id"].is_string() {
                server
            } else {
                &server["users"][0]
            };
            (server, user, &user["id"])
        }
        "trojan" => {
            let server = if settings["address"].is_string() {
                settings
            } else {
                &settings["servers"][0]
            };
            (server, server, &server["password"])
        }
        _ => anyhow::bail!("protocol"),
    };
    let stream = &out["streamSettings"];
    let network = crate::core::network(stream["network"].as_str().unwrap_or("tcp"))?;
    let security = stream["security"]
        .as_str()
        .unwrap_or("none")
        .to_ascii_lowercase();
    ensure!(matches!(security.as_str(), "tls" | "reality" | "none"));
    let tls = &stream[format!("{security}Settings")];
    let transport = match network {
        "tcp" if stream["rawSettings"].is_object() => &stream["rawSettings"],
        "xhttp" if !stream["xhttpSettings"].is_object() => &stream["splithttpSettings"],
        _ => &stream[format!("{network}Settings")],
    };
    let mut url = Url::parse(&format!("{protocol}://localhost"))?;
    let address = server["address"].as_str().context("address")?;
    ensure!(!address.contains(['/', '?', '#', '@']));
    if let Ok(ip) = address.parse::<std::net::IpAddr>() {
        url.set_ip_host(ip).ok().context("address")?;
    } else {
        url.set_host(Some(address))?;
    }
    let port = u16::try_from(server["port"].as_u64().context("port")?)?;
    url.set_port(Some(port)).ok().context("port")?;
    url.set_username(&key.as_str().context("id")?.replace('%', "%25"))
        .ok()
        .context("id")?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("type", network)
            .append_pair("security", &security);
        for (key, value) in [
            ("flow", &user["flow"]),
            ("encryption", &user["encryption"]),
            ("sni", &tls["serverName"]),
            ("fp", &tls["fingerprint"]),
            (
                "pbk",
                if security == "reality" && tls["password"].as_str().is_some_and(|s| !s.is_empty())
                {
                    &tls["password"]
                } else {
                    &tls["publicKey"]
                },
            ),
            ("pqv", &tls["mldsa65Verify"]),
            ("pcs", &tls["pinnedPeerCertSha256"]),
            ("sid", &tls["shortId"]),
            ("spx", &tls["spiderX"]),
            ("vcn", &tls["verifyPeerCertByName"]),
            (
                "host",
                if transport["host"].is_string() {
                    &transport["host"]
                } else {
                    &transport["headers"]["Host"]
                },
            ),
            ("path", &transport["path"]),
            ("mode", &transport["mode"]),
            ("serviceName", &transport["serviceName"]),
            ("authority", &transport["authority"]),
        ] {
            if let Some(v) = value.as_str() {
                q.append_pair(key, v);
            }
        }
        if network == "grpc" && transport["multiMode"] == true {
            q.append_pair("mode", "multi");
        }
        if network == "tcp" && transport["header"]["type"] == "http" {
            q.append_pair("headerType", "http");
            let request = &transport["header"]["request"];
            for (field, values) in [
                ("host", &request["headers"]["Host"]),
                ("path", &request["path"]),
            ] {
                if let Some(list) = values.as_array() {
                    q.append_pair(
                        field,
                        &list
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                } else if let Some(v) = values.as_str() {
                    q.append_pair(field, v);
                }
            }
        }
        if let Some(alpn) = tls["alpn"].as_array() {
            q.append_pair(
                "alpn",
                &alpn
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        if network == "xhttp" && transport["extra"].is_null() {
            let mut opts = transport.clone();
            if let Some(map) = opts.as_object_mut() {
                map.retain(|k, _| !matches!(k.as_str(), "host" | "path" | "mode" | "extra"));
                if !map.is_empty() {
                    q.append_pair("extra", &opts.to_string());
                }
            }
        }
        for (key, v) in [("extra", &transport["extra"]), ("fm", &stream["finalmask"])] {
            if v.is_object() {
                q.append_pair(key, &v.to_string());
            }
        }
    }
    url.set_fragment(Some(&title.replace('%', "%25")));
    crate::core::node(url.as_str())?;
    Ok(url.into())
}

#[test]
fn explicit_variants() {
    let data = r#"[{"remarks":"Авто №1","outbounds":[{"protocol":"freedom"},{"protocol":"vless","settings":{"vnext":[{"address":"example.org","port":443,"users":[{"id":"key"}]}]},"streamSettings":{"network":"tcp","security":"tls"}},{"tag":"fi-2","protocol":"vless","settings":{"vnext":[{"address":"example.net","port":443,"users":[{"id":"key"}]}]},"streamSettings":{"network":"ws","security":"tls","wsSettings":{"path":"/a?b=c&d"}}}]}]"#;
    let links = profiles(data).unwrap();
    assert_eq!(links.len(), 1);
    let links: Vec<_> = links[0].lines().collect();
    assert_eq!(crate::core::node(&links[0]).unwrap().title, "Авто №1");
    assert_eq!(
        crate::core::node(&links[1]).unwrap().title,
        "Авто №1 · fi-2"
    );
    assert!(links[1].contains("path=%2Fa%3Fb%3Dc%26d"));
    assert!(profiles("[]").is_err());
}
