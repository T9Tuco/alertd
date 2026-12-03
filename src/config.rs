use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Clone, Default)]
pub struct Config {
    #[serde(default = "d_listen")]
    pub listen: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub peer: String,
    #[serde(default = "d_peer_name")]
    pub peer_name: String,
    #[serde(default = "d_state")]
    pub state_dir: String,
    #[serde(default = "d_wave")]
    pub wave_threshold: u32,
    #[serde(default = "d_dedup")]
    pub dedup_secs: u64,
    #[serde(default)]
    pub check_backups: bool,
    #[serde(default = "d_stale")]
    pub backup_stale_hours: u64,
    #[serde(default = "d_digest")]
    pub digest_hour: u32,
    #[serde(default = "d_grace")]
    pub down_grace_secs: u64,
    #[serde(default)]
    pub ignore_guests: Vec<String>,
    #[serde(default = "d_prio")]
    pub priority_scenarios: Vec<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub webhooks: HashMap<String, String>,
    #[serde(skip)]
    pub node: String,
}

fn d_listen() -> String {
    "0.0.0.0:9877".into()
}
fn d_peer_name() -> String {
    "Peer".into()
}
fn d_state() -> String {
    "/var/lib/alertd".into()
}
fn d_wave() -> u32 {
    5
}
fn d_dedup() -> u64 {
    900
}
fn d_stale() -> u64 {
    30
}
fn d_digest() -> u32 {
    8
}
fn d_grace() -> u64 {
    120
}
fn d_prio() -> Vec<String> {
    vec!["ssh".into(), "vaultwarden".into(), "proxmox".into(), "pve".into()]
}

pub fn load(path: &str) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut cfg: Config = toml::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    cfg.node = crate::util::hostname();
    Ok(cfg)
}
