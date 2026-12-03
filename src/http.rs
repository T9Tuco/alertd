use crate::config::Config;
use crate::model::{Alert, Sev};
use crate::sender::Sender;
use serde_json::Value;
use std::io::Read;
use std::sync::Arc;
use tiny_http::{Header, Method, Request, Response, Server};

pub fn serve(cfg: Arc<Config>, tx: Sender) {
    let server = match Server::http(&cfg.listen) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("listen {}: {e}", cfg.listen);
            std::process::exit(1);
        }
    };
    for _ in 0..4 {
        let s = server.clone();
        let cfg = cfg.clone();
        let tx = tx.clone();
        std::thread::spawn(move || {
            while let Ok(req) = s.recv() {
                handle(&cfg, &tx, req);
            }
        });
    }
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h: &&Header| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_string())
}

fn handle(cfg: &Config, tx: &Sender, mut req: Request) {
    let local = req
        .remote_addr()
        .map(|a| a.ip().is_loopback())
        .unwrap_or(false);
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let method = req.method().clone();
    let token = header(&req, "X-Alertd-Token").unwrap_or_default();
    let mut body = String::new();
    if method == Method::Post {
        let _ = req.as_reader().take(262144).read_to_string(&mut body);
    }
    let (code, text) = route(cfg, tx, &method, &path, local, &token, &body);
    let _ = req.respond(Response::from_string(text).with_status_code(code));
}

pub fn route(
    cfg: &Config,
    tx: &Sender,
    method: &Method,
    path: &str,
    local: bool,
    token: &str,
    body: &str,
) -> (u16, String) {
    match (method, path) {
        (Method::Get, "/health") => {
            if !cfg.token.is_empty() && token == cfg.token {
                (200, "ok".into())
            } else {
                (403, "forbidden".into())
            }
        }
        (Method::Post, "/event") if local => match serde_json::from_str::<Alert>(body) {
            Ok(a) => {
                tx.send(a);
                (200, "queued".into())
            }
            Err(e) => (400, e.to_string()),
        },
        (Method::Post, "/crowdsec") if local => match serde_json::from_str::<Value>(body) {
            Ok(v) => {
                for a in crowdsec_alerts(cfg, &v) {
                    tx.send(a);
                }
                (200, "queued".into())
            }
            Err(e) => (400, e.to_string()),
        },
        (_, "/event") | (_, "/crowdsec") => (403, "forbidden".into()),
        _ => (404, "not found".into()),
    }
}

pub fn crowdsec_alerts(cfg: &Config, v: &Value) -> Vec<Alert> {
    let items: Vec<&Value> = match v.as_array() {
        Some(a) => a.iter().collect(),
        None => vec![v],
    };
    items
        .into_iter()
        .map(|al| {
            let ip = al["source"]["ip"]
                .as_str()
                .or_else(|| al["source"]["value"].as_str())
                .unwrap_or("?");
            let scen = al["scenario"].as_str().unwrap_or("?");
            let cn = al["source"]["cn"].as_str().unwrap_or("");
            let prio = cfg
                .priority_scenarios
                .iter()
                .any(|p| scen.to_lowercase().contains(&p.to_lowercase()));
            if prio {
                Alert::new(
                    Sev::Crit,
                    "security",
                    format!("CrowdSec Ban: {scen}"),
                    format!("`{ip}` {cn}"),
                )
                .key(format!("ban:{ip}:{scen}"))
            } else {
                Alert::new(
                    Sev::Warn,
                    "security",
                    "CrowdSec Bans",
                    format!("`{ip}` {scen} {cn}"),
                )
                .batch("crowdsec", 60, cfg.wave_threshold)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowdsec_priority_and_batch() {
        let cfg = Config {
            priority_scenarios: vec!["ssh".into()],
            wave_threshold: 5,
            ..Default::default()
        };
        let v: Value = serde_json::from_str(
            r#"[{"scenario":"crowdsecurity/ssh-bf","source":{"ip":"1.2.3.4","cn":"DE"}},
                {"scenario":"gitea-auth","source":{"ip":"5.6.7.8"}}]"#,
        )
        .unwrap();
        let a = crowdsec_alerts(&cfg, &v);
        assert_eq!(a[0].sev, Sev::Crit);
        assert!(a[0].batch.is_none());
        assert_eq!(a[1].sev, Sev::Warn);
        assert_eq!(a[1].batch.as_deref(), Some("crowdsec"));
    }
}
