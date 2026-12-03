mod config;
mod http;
mod journal;
mod model;
mod peer;
mod poll;
mod sender;
mod util;

use model::{Alert, Sev};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

const CONFIG_PATH: &str = "/etc/alertd/config.toml";

fn local_url() -> String {
    let port = std::env::var("ALERTD_PORT").unwrap_or_else(|_| "9877".into());
    format!("http://127.0.0.1:{port}/event")
}

fn post_local(a: &Alert) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into();
    let body = serde_json::to_string(a).map_err(|e| e.to_string())?;
    let r = agent
        .post(&local_url())
        .header("Content-Type", "application/json")
        .send(body.as_str())
        .map_err(|e| e.to_string())?;
    if r.status().as_u16() == 200 {
        Ok(())
    } else {
        Err(format!("status {}", r.status()))
    }
}

pub fn mail_alert(raw: &str) -> Alert {
    let (head, body) = raw.split_once("\n\n").unwrap_or((raw, ""));
    let header = |name: &str| {
        head.lines()
            .find(|l| l.to_lowercase().starts_with(&format!("{name}:")))
            .map(|l| l[name.len() + 1..].trim().to_string())
            .unwrap_or_default()
    };
    let subject = header("subject");
    let from = header("from");
    let title = if subject.is_empty() { "(kein Betreff)".to_string() } else { subject.clone() };
    let text = format!("Von: {from}\n```\n{}\n```", util::truncate(&body.replace("```", "'''"), 1500));
    let smart_bad = subject.to_lowercase().contains("smart")
        && ["FAILED", "Prefailure", "Offline uncorrectable", "Currently unreadable"]
            .iter()
            .any(|k| body.contains(k));
    let sev = if smart_bad { Sev::Crit } else { Sev::Info };
    Alert::new(sev, "general", title.clone(), text)
        .key(format!("mail:{}", util::truncate(&title, 80)))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("mail") => {
            let mut raw = String::new();
            let _ = std::io::stdin().take(65536).read_to_string(&mut raw);
            if let Err(e) = post_local(&mail_alert(&raw)) {
                eprintln!("alertd mail: {e}");
                std::process::exit(75);
            }
        }
        Some("send") if args.len() >= 6 => {
            let sev = match args[2].as_str() {
                "crit" => Sev::Crit,
                "warn" => Sev::Warn,
                "ok" => Sev::Ok,
                _ => Sev::Info,
            };
            let a = Alert::new(sev, &args[3], args[4].clone(), args[5].clone());
            if let Err(e) = post_local(&a) {
                eprintln!("alertd send: {e}");
                std::process::exit(1);
            }
        }
        Some("check-config") => match config::load(args.get(2).map(|s| s.as_str()).unwrap_or(CONFIG_PATH)) {
            Ok(c) => println!("ok: node {}, {} webhooks, peer '{}'", c.node, c.webhooks.len(), c.peer),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        },
        Some(_) => {
            eprintln!("usage: alertd [mail | send <info|ok|warn|crit> <channel> <title> <body> | check-config [path]]");
            std::process::exit(2);
        }
        None => daemon(),
    }
}

fn daemon() {
    let path = std::env::var("ALERTD_CONFIG").unwrap_or_else(|_| CONFIG_PATH.into());
    let cfg = match config::load(&path) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let _ = std::fs::create_dir_all(&cfg.state_dir);
    let tx = sender::start(cfg.clone());
    http::serve(cfg.clone(), tx.clone());
    {
        let (c, t) = (cfg.clone(), tx.clone());
        std::thread::spawn(move || journal::run(c, t));
    }
    {
        let (c, t) = (cfg.clone(), tx.clone());
        std::thread::spawn(move || peer::run(c, t));
    }
    tx.send(
        Alert::new(Sev::Info, "general", format!("alertd gestartet auf {}", cfg.node), "Version ".to_string() + env!("CARGO_PKG_VERSION"))
            .key("start")
            .cooldown(300),
    );
    poll::Poller::new(cfg, tx).run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_parsing_and_smart_escalation() {
        let m = mail_alert("From: root\nSubject: SMART error on /dev/sda\n\nDevice: FAILED now\n");
        assert_eq!(m.sev, Sev::Crit);
        assert_eq!(m.title, "SMART error on /dev/sda");
        let c = mail_alert("Subject: Cron <root@x> job\n\nok ``` fine\n");
        assert_eq!(c.sev, Sev::Info);
        assert!(!c.body.contains("``` fine"));
    }
}
