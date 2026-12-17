use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub kill: bool,
    pub lan: bool,
    pub sniff: bool,
    pub only: bool,
    pub ipv4: bool,
    pub direct: String,
    pub vpn: String,
    pub block: String,
    pub mtu: String,
}

fn targets(text: &str) -> Result<(Vec<String>, Vec<String>)> {
    let mut domains = vec![];
    let mut ips = vec![];
    for item in text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        let (addr, prefix) = item
            .split_once('/')
            .map_or((item, None), |(a, b)| (a, Some(b)));
        if let Ok(ip) = addr.parse::<IpAddr>() {
            if let Some(p) = prefix {
                ensure!(
                    p.parse::<u8>()
                        .is_ok_and(|n| n <= if ip.is_ipv4() { 32 } else { 128 }),
                    "Неверная маска сети"
                );
            }
            ips.push(item.to_owned());
        } else {
            let name = item.trim_start_matches("*.").trim_end_matches('.');
            ensure!(
                prefix.is_none()
                    && name.len() <= 253
                    && name.split('.').all(|l| !l.is_empty()
                        && l.len() <= 63
                        && !l.starts_with('-')
                        && !l.ends_with('-')
                        && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')),
                "Укажите домен, IP или CIDR без URL"
            );
            domains.push(format!("domain:{}", name.to_lowercase()));
        }
    }
    Ok((domains, ips))
}
impl Policy {
    pub fn apply(&self, c: &mut Value, tun: bool) -> Result<()> {
        let mtu = if self.mtu.is_empty() {
            1500
        } else {
            self.mtu.parse::<u16>().unwrap_or(0)
        };
        ensure!(
            (1280..=1500).contains(&mtu),
            "MTU должен быть от 1280 до 1500"
        );
        if tun {
            c["inbounds"][0]["settings"]["mtu"] = json!(mtu);
        }
        if self.sniff {
            for inbound in c["inbounds"].as_array_mut().unwrap() {
                inbound["sniffing"] =
                    json!({"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true});
            }
        }
        let mut rules = vec![];
        for (input, tag) in [
            (&self.block, "block"),
            (&self.vpn, "vpn"),
            (&self.direct, "direct"),
        ] {
            let (domains, ips) = targets(input)?;
            if !domains.is_empty() {
                rules.push(json!({"type":"field","domain":domains,"outboundTag":tag}));
            }
            if !ips.is_empty() {
                rules.push(json!({"type":"field","ip":ips,"outboundTag":tag}));
            }
        }
        if self.lan {
            rules.push(json!({"type":"field","ip":["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","127.0.0.0/8","169.254.0.0/16","::1/128","fc00::/7","fe80::/10"],"outboundTag":"direct"}));
        }
        if self.only {
            ensure!(!self.vpn.trim().is_empty(), "Заполните белый список VPN");
            rules.push(json!({"type":"field","network":"tcp,udp","outboundTag":"direct"}));
        }
        if self.ipv4 {
            c["outbounds"][0]["streamSettings"]["sockopt"]["domainStrategy"] = json!("ForceIPv4");
        }
        c["outbounds"].as_array_mut().unwrap().extend([
            json!({"tag":"direct","protocol":"freedom"}),
            json!({"tag":"block","protocol":"blackhole"}),
        ]);
        c["routing"] = json!({"domainStrategy":"AsIs","rules":rules});
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn networks() {
        assert!(targets("10.0.0.0/33").is_err());
        assert!(targets("https://example.net").is_err());
        let (d, i) = targets("*.example.org, 192.168.1.0/24 ::1").unwrap();
        assert_eq!(d, ["domain:example.org"]);
        assert_eq!(i.len(), 2);
    }
    #[test]
    fn priority() {
        let p = Policy {
            only: true,
            block: "deny.test".into(),
            vpn: "example.com".into(),
            direct: "10.0.0.1".into(),
            ..Default::default()
        };
        let mut c = json!({"outbounds":[{}]});
        p.apply(&mut c, false).unwrap();
        let tags: Vec<_> = c["routing"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["outboundTag"].as_str().unwrap())
            .collect();
        assert_eq!(tags, ["block", "vpn", "direct", "direct"]);
    }
}
