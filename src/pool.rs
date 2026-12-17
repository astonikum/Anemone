use crate::{Settings, core};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::HashMap;

// Earlier releases stored each tagged JSON outbound as a separate server.
pub fn migrate(s: &mut Settings) {
    if s.selected == "auto" {
        s.selected = s
            .groups
            .iter()
            .flat_map(|g| &g.links)
            .next()
            .cloned()
            .unwrap_or_default();
    }
    for g in &mut s.groups {
        if g.links.iter().any(|v| v.contains('\n')) {
            continue;
        }
        let names: HashMap<_, _> = g
            .links
            .iter()
            .enumerate()
            .filter_map(|(i, l)| Some((core::node(l).ok()?.title, i)))
            .collect();
        let mut hidden = vec![];
        let selected = g.links.iter().position(|l| l == &s.selected);
        let mut primary = selected;
        for i in 0..g.links.len() {
            let Ok(n) = core::node(&g.links[i]) else {
                continue;
            };
            let Some((base, _)) = n.title.rsplit_once(" · ") else {
                continue;
            };
            if let Some(&j) = names.get(base)
                && j < i
                && !hidden.contains(&j)
            {
                let extra = g.links[i].clone();
                g.links[j].push('\n');
                g.links[j].push_str(&extra);
                hidden.push(i);
                if selected == Some(i) {
                    primary = Some(j);
                }
            }
        }
        if let Some(i) = primary {
            s.selected = g.links[i].clone();
        }
        for i in hidden.into_iter().rev() {
            g.links.remove(i);
        }
    }
}

pub fn configure(c: &mut Value, link: &str) -> Result<()> {
    if !link.contains('\n') {
        return Ok(());
    }
    let outs = c["outbounds"].as_array_mut().unwrap();
    let ipv4 = outs[0]["streamSettings"]["sockopt"]["domainStrategy"] == "ForceIPv4";
    outs[0]["tag"] = json!("vpn-0");
    for (i, l) in link.lines().enumerate().skip(1) {
        ensure!(i < 500, "Слишком много адресов");
        let mut out = core::node(l)?.out;
        out["tag"] = json!(format!("vpn-{i}"));
        if ipv4 {
            out["streamSettings"]["sockopt"]["domainStrategy"] = json!("ForceIPv4");
        }
        outs.push(out);
    }
    c["observatory"] = json!({"subjectSelector":["vpn-"],"probeURL":"https://www.gstatic.com/generate_204","probeInterval":"15s","enableConcurrency":true});
    c["api"]["services"] = json!(["StatsService", "RoutingService"]);
    if c["routing"].is_null() {
        c["routing"] = json!({"rules":[]});
    }
    let routing = &mut c["routing"];
    routing["balancers"] = json!([{"tag":"auto","selector":["vpn-"],"strategy":{"type":"leastPing"},"fallbackTag":"vpn-0"}]);
    let rules = routing["rules"].as_array_mut().unwrap();
    for rule in rules.iter_mut().filter(|r| r["outboundTag"] == "vpn") {
        rule.as_object_mut().unwrap().remove("outboundTag");
        rule["balancerTag"] = json!("auto");
    }
    rules.push(json!({"type":"field","network":"tcp,udp","balancerTag":"auto"}));
    Ok(())
}

#[test]
fn respects_rules() {
    let a = "vless://key@example.org:443#Auto";
    let b = "vless://key@example.net:443#Auto%20%C2%B7%20fi-1";
    let mut s = Settings {
        selected: b.into(),
        groups: vec![crate::Group {
            links: vec![a.into(), b.into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    migrate(&mut s);
    assert_eq!(s.groups[0].links.len(), 1);
    s.selected = "auto".into();
    migrate(&mut s);
    assert_eq!(s.selected, format!("{a}\n{b}"));
    let mut c = json!({"outbounds":[core::node(a).unwrap().out],"api":{}});
    let policy = crate::policy::Policy {
        only: true,
        vpn: "example.org".into(),
        block: "deny.test".into(),
        ipv4: true,
        ..Default::default()
    };
    policy.apply(&mut c, false).unwrap();
    configure(&mut c, &s.selected).unwrap();
    assert_eq!(c["routing"]["rules"][0]["outboundTag"], "block");
    assert_eq!(c["routing"]["rules"][1]["balancerTag"], "auto");
    assert_eq!(c["routing"]["rules"][2]["outboundTag"], "direct");
    assert_eq!(
        c["outbounds"][3]["streamSettings"]["sockopt"]["domainStrategy"],
        "ForceIPv4"
    );
}
