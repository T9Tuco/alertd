use crate::config::Config;
use crate::model::{Alert, Sev};
use crate::sender::Sender;
use crate::util;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

#[derive(Serialize, Deserialize, Default)]
struct Persist {
    seen: HashMap<String, String>,
    alerted: Vec<String>,
    last_task_end: u64,
    last_ok_end: u64,
    digest_day: String,
}

pub struct Poller {
    cfg: Arc<Config>,
    tx: Sender,
    seen: HashMap<String, String>,
    alerted: HashSet<String>,
    down_since: HashMap<String, u64>,
    levels: HashMap<String, u8>,
    quorum_bad: u32,
    failed_units: HashSet<String>,
    last_task_end: u64,
    last_ok_end: u64,
    ok_times: Vec<u64>,
    digest_day: String,
    running: usize,
    total: usize,
    root_pct: f64,
    tick: u64,
    path: String,
}

pub fn level_for(cur: u8, pct: f64, warn: f64, crit: f64) -> u8 {
    if pct >= crit || (cur == 2 && pct >= crit - 3.0) {
        2
    } else if pct >= warn || (cur >= 1 && pct >= warn - 5.0) {
        1
    } else {
        0
    }
}

impl Poller {
    pub fn new(cfg: Arc<Config>, tx: Sender) -> Self {
        let path = format!("{}/state.json", cfg.state_dir);
        let p: Persist = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Poller {
            cfg,
            tx,
            seen: p.seen,
            alerted: p.alerted.into_iter().collect(),
            down_since: HashMap::new(),
            levels: HashMap::new(),
            quorum_bad: 0,
            failed_units: HashSet::new(),
            last_task_end: p.last_task_end,
            last_ok_end: p.last_ok_end,
            ok_times: vec![],
            digest_day: p.digest_day,
            running: 0,
            total: 0,
            root_pct: 0.0,
            tick: 0,
            path,
        }
    }

    pub fn run(&mut self) -> ! {
        loop {
            self.tick += 1;
            self.resources();
            self.quorum();
            if self.tick % 5 == 1 {
                self.units();
            }
            if self.tick % 360 == 5 {
                self.smart();
            }
            if self.cfg.check_backups && self.tick % 10 == 2 {
                self.backups();
            }
            self.digest();
            self.save();
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn save(&self) {
        let p = Persist {
            seen: self.seen.clone(),
            alerted: self.alerted.iter().cloned().collect(),
            last_task_end: self.last_task_end,
            last_ok_end: self.last_ok_end,
            digest_day: self.digest_day.clone(),
        };
        if let Ok(s) = serde_json::to_string(&p) {
            let _ = std::fs::write(&self.path, s);
        }
    }

    fn send(&self, a: Alert) {
        self.tx.send(a);
    }

    fn level(&mut self, key: &str, label: &str, pct: f64, warn: f64, crit: f64, detail: &str) {
        let cur = *self.levels.get(key).unwrap_or(&0);
        let new = level_for(cur, pct, warn, crit);
        if new == cur {
            return;
        }
        self.levels.insert(key.to_string(), new);
        let (sev, title) = match new {
            2 => (Sev::Crit, format!("{label} kritisch")),
            1 => (Sev::Warn, format!("{label} hoch")),
            _ => (Sev::Ok, format!("{label} wieder normal")),
        };
        self.send(Alert::new(
            sev,
            "general",
            title,
            format!("{pct:.0} % belegt{detail}"),
        ));
    }

    fn flag(&mut self, key: &str, bad: bool, title_bad: &str, title_ok: &str, body: &str) {
        let cur = *self.levels.get(key).unwrap_or(&0);
        if bad && cur == 0 {
            self.levels.insert(key.to_string(), 2);
            self.send(Alert::new(Sev::Crit, "general", title_bad, body));
        } else if !bad && cur == 2 {
            self.levels.insert(key.to_string(), 0);
            self.send(Alert::new(Sev::Ok, "general", title_ok, body));
        }
    }

    fn resources(&mut self) {
        let Some(out) = util::run("pvesh", &["get", "/cluster/resources", "--output-format", "json"], 30) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(&out) else {
            return;
        };
        let Some(arr) = v.as_array() else {
            return;
        };
        let now = util::now();
        let node = self.cfg.node.clone();
        let (mut running, mut total) = (0usize, 0usize);
        for r in arr {
            if r["node"].as_str() != Some(node.as_str()) {
                continue;
            }
            match r["type"].as_str().unwrap_or("") {
                "lxc" | "qemu" => {
                    if r["template"].as_i64() == Some(1) {
                        continue;
                    }
                    let id = r["vmid"].as_i64().unwrap_or(0).to_string();
                    let name = r["name"].as_str().unwrap_or("?").to_string();
                    if self.cfg.ignore_guests.contains(&id) {
                        continue;
                    }
                    total += 1;
                    if r["status"].as_str() == Some("running") {
                        running += 1;
                        self.seen.insert(id.clone(), name.clone());
                        self.down_since.remove(&id);
                        if self.alerted.remove(&id) {
                            self.send(Alert::new(
                                Sev::Ok,
                                "general",
                                format!("Gast wieder online: {name} ({id})"),
                                format!("Node {node}"),
                            ));
                        }
                    } else if self.seen.contains_key(&id) {
                        let since = *self.down_since.entry(id.clone()).or_insert(now);
                        if now - since >= self.cfg.down_grace_secs && !self.alerted.contains(&id) {
                            self.alerted.insert(id.clone());
                            self.send(Alert::new(
                                Sev::Crit,
                                "general",
                                format!("Gast down: {name} ({id})"),
                                format!("Node {node}, seit {} Minuten nicht laufend", (now - since) / 60),
                            ));
                        }
                    }
                }
                "node" => {
                    let d = r["disk"].as_f64().unwrap_or(0.0);
                    let md = r["maxdisk"].as_f64().unwrap_or(0.0);
                    if md > 0.0 {
                        let pct = d / md * 100.0;
                        self.root_pct = pct;
                        self.level(
                            &format!("disk:{node}"),
                            &format!("Root-Disk {node}"),
                            pct,
                            80.0,
                            90.0,
                            "",
                        );
                    }
                    let m = r["mem"].as_f64().unwrap_or(0.0);
                    let mm = r["maxmem"].as_f64().unwrap_or(0.0);
                    if mm > 0.0 {
                        self.level(&format!("mem:{node}"), &format!("RAM {node}"), m / mm * 100.0, 90.0, 97.0, "");
                    }
                }
                "storage" => {
                    let name = r["storage"].as_str().unwrap_or("?").to_string();
                    let d = r["disk"].as_f64().unwrap_or(0.0);
                    let md = r["maxdisk"].as_f64().unwrap_or(0.0);
                    if md > 0.0 {
                        self.level(
                            &format!("storage:{node}:{name}"),
                            &format!("Storage {name}"),
                            d / md * 100.0,
                            80.0,
                            90.0,
                            &format!(" (Node {node})"),
                        );
                    }
                }
                _ => {}
            }
        }
        self.running = running;
        self.total = total;
    }

    fn quorum(&mut self) {
        let Some(out) = util::run("pvesh", &["get", "/cluster/status", "--output-format", "json"], 30) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(&out) else {
            return;
        };
        let Some(c) = v.as_array().and_then(|a| a.iter().find(|e| e["type"] == "cluster")) else {
            return;
        };
        if c["quorate"].as_i64() == Some(0) {
            self.quorum_bad += 1;
            if self.quorum_bad == 2 {
                self.send(Alert::new(
                    Sev::Crit,
                    "general",
                    "Cluster ohne Quorum",
                    format!("Gesehen von {}", self.cfg.node),
                ));
            }
        } else {
            if self.quorum_bad >= 2 {
                self.send(Alert::new(Sev::Ok, "general", "Quorum wiederhergestellt", format!("Gesehen von {}", self.cfg.node)));
            }
            self.quorum_bad = 0;
        }
    }

    fn units(&mut self) {
        let Some(out) = util::run("systemctl", &["--failed", "--no-legend", "--plain", "--no-pager"], 20) else {
            return;
        };
        let now: HashSet<String> = out
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .map(|s| s.to_string())
            .collect();
        let mut new: Vec<&String> = now.difference(&self.failed_units).collect();
        new.sort();
        for u in new {
            self.send(
                Alert::new(Sev::Warn, "general", "Systemd-Units fehlgeschlagen", format!("{u} auf {}", self.cfg.node))
                    .batch("units", 60, 0),
            );
        }
        self.failed_units = now;
    }

    fn smart(&mut self) {
        let Some(out) = util::run("smartctl", &["--scan", "-j"], 30) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(&out) else {
            return;
        };
        let Some(devs) = v["devices"].as_array() else {
            return;
        };
        for d in devs {
            let (Some(name), Some(ty)) = (d["name"].as_str(), d["type"].as_str()) else {
                continue;
            };
            let Some(o) = util::run("smartctl", &["-H", "-A", "-j", "-n", "standby", "-d", ty, name], 40) else {
                continue;
            };
            let Ok(j) = serde_json::from_str::<Value>(&o) else {
                continue;
            };
            let model = j["model_name"].as_str().unwrap_or("?").to_string();
            let node = self.cfg.node.clone();
            if let Some(passed) = j["smart_status"]["passed"].as_bool() {
                self.flag(
                    &format!("smart:{node}:{name}"),
                    !passed,
                    &format!("SMART-Fehler {name}"),
                    &format!("SMART wieder ok {name}"),
                    &format!("{model} auf {node}"),
                );
            }
            if let Some(t) = j["temperature"]["current"].as_f64() {
                let (w, c) = if ty == "nvme" { (70.0, 80.0) } else { (50.0, 60.0) };
                self.level(
                    &format!("temp:{node}:{name}"),
                    &format!("Temperatur {name}"),
                    t,
                    w,
                    c,
                    &format!(" ({t:.0} Grad, {model}, {node})"),
                );
            }
        }
    }

    fn backups(&mut self) {
        let path = format!("/nodes/{}/tasks", self.cfg.node);
        let Some(out) = util::run(
            "pvesh",
            &["get", &path, "--typefilter", "vzdump", "--limit", "30", "--output-format", "json"],
            30,
        ) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(&out) else {
            return;
        };
        let Some(arr) = v.as_array() else {
            return;
        };
        let first = self.last_task_end == 0;
        let mut tasks: Vec<&Value> = arr.iter().filter(|t| t["endtime"].as_u64().is_some()).collect();
        tasks.sort_by_key(|t| t["endtime"].as_u64().unwrap_or(0));
        let mut newest = self.last_task_end;
        for t in tasks {
            let end = t["endtime"].as_u64().unwrap_or(0);
            let status = t["status"].as_str().unwrap_or("");
            if status == "OK" || status.starts_with("WARNINGS") {
                self.last_ok_end = self.last_ok_end.max(end);
            }
            if end <= self.last_task_end {
                continue;
            }
            newest = newest.max(end);
            if first {
                continue;
            }
            let detail = format!("{} auf {}", t["id"].as_str().unwrap_or("alle"), self.cfg.node);
            if status == "OK" {
                self.ok_times.push(end);
            } else if status.starts_with("WARNINGS") {
                self.ok_times.push(end);
                self.send(Alert::new(Sev::Warn, "backup", "Backup mit Warnungen", format!("{detail}\n{status}")));
            } else {
                self.send(Alert::new(
                    Sev::Crit,
                    "backup",
                    "Backup fehlgeschlagen",
                    format!("{detail}\n{}", util::truncate(status, 500)),
                ));
            }
        }
        self.last_task_end = newest;
        if self.last_ok_end > 0 {
            let age_h = util::now().saturating_sub(self.last_ok_end) / 3600;
            let stale = age_h >= self.cfg.backup_stale_hours;
            self.levels.remove("never");
            let cur = *self.levels.get("backup-stale").unwrap_or(&0);
            if stale && cur == 0 {
                self.levels.insert("backup-stale".into(), 2);
                self.send(Alert::new(
                    Sev::Crit,
                    "backup",
                    "Backup ausgeblieben",
                    format!("Letztes erfolgreiches Backup auf {} vor {age_h} Stunden", self.cfg.node),
                ));
            } else if !stale && cur == 2 {
                self.levels.insert("backup-stale".into(), 0);
                self.send(Alert::new(Sev::Ok, "backup", "Backup wieder aktuell", format!("Node {}", self.cfg.node)));
            }
        }
    }

    fn digest(&mut self) {
        let (day, hour) = util::local_day_hour();
        if day.is_empty() || hour < self.cfg.digest_hour || day == self.digest_day {
            return;
        }
        self.digest_day = day;
        let cutoff = util::now().saturating_sub(86400);
        self.ok_times.retain(|t| *t >= cutoff);
        let node = self.cfg.node.clone();
        self.send(Alert::new(
            Sev::Info,
            "general",
            format!("alertd Tagesbericht {node}"),
            format!(
                "Gaeste laufend: {}/{}\nRoot-Disk: {:.0} %\nFehlgeschlagene Units: {}",
                self.running,
                self.total,
                self.root_pct,
                self.failed_units.len()
            ),
        ));
        if self.cfg.check_backups {
            self.send(Alert::new(
                Sev::Info,
                "backup",
                format!("Backup Tagesbericht {node}"),
                format!("{} erfolgreiche Backup-Jobs in den letzten 24 Stunden", self.ok_times.len()),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis() {
        assert_eq!(level_for(0, 79.0, 80.0, 90.0), 0);
        assert_eq!(level_for(0, 85.0, 80.0, 90.0), 1);
        assert_eq!(level_for(1, 76.0, 80.0, 90.0), 1);
        assert_eq!(level_for(1, 74.0, 80.0, 90.0), 0);
        assert_eq!(level_for(1, 91.0, 80.0, 90.0), 2);
        assert_eq!(level_for(2, 88.0, 80.0, 90.0), 2);
        assert_eq!(level_for(2, 86.0, 80.0, 90.0), 1);
    }
}
