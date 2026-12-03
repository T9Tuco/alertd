use crate::config::Config;
use crate::model::{Alert, Sev};
use crate::sender::Sender;
use std::sync::Arc;
use std::time::Duration;

pub fn run(cfg: Arc<Config>, tx: Sender) {
    if cfg.peer.is_empty() {
        return;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!("{}/health", cfg.peer.trim_end_matches('/'));
    let mut fails = 0u32;
    let mut down = false;
    loop {
        std::thread::sleep(Duration::from_secs(30));
        let ok = agent
            .get(&url)
            .header("X-Alertd-Token", &cfg.token)
            .call()
            .map(|r| r.status().as_u16() == 200)
            .unwrap_or(false);
        if ok {
            if down {
                down = false;
                tx.send(Alert::new(
                    Sev::Ok,
                    "general",
                    format!("{} wieder erreichbar", cfg.peer_name),
                    format!("alertd auf {} antwortet wieder", cfg.peer_name),
                ));
            }
            fails = 0;
        } else {
            fails += 1;
            if fails >= 6 && !down {
                down = true;
                tx.send(Alert::new(
                    Sev::Crit,
                    "general",
                    format!("{} nicht erreichbar", cfg.peer_name),
                    format!(
                        "alertd auf {} antwortet seit 3 Minuten nicht (Node oder Dienst down)",
                        cfg.peer_name
                    ),
                ));
            }
        }
    }
}
