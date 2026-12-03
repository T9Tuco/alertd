use crate::config::Config;
use crate::model::{Alert, Sev};
use crate::util;
use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Sender {
    tx: mpsc::Sender<Alert>,
}

impl Sender {
    pub fn send(&self, a: Alert) {
        let _ = self.tx.send(a);
    }
}

struct Batch {
    first: Instant,
    window: u64,
    wave: u32,
    channel: String,
    title: String,
    sev: Sev,
    lines: Vec<String>,
}

struct Worker {
    cfg: Arc<Config>,
    agent: ureq::Agent,
    last: HashMap<String, Instant>,
    last_post: HashMap<String, Instant>,
    batches: HashMap<String, Batch>,
    spool: Vec<Alert>,
    spool_path: String,
}

pub fn start(cfg: Arc<Config>) -> Sender {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut w = Worker::new(cfg);
        w.run(rx);
    });
    Sender { tx }
}

pub fn payload(a: &Alert, node: &str) -> String {
    let ping = a.sev == Sev::Crit;
    let content = if ping { "@everyone" } else { "" };
    let parse: Vec<&str> = if ping { vec!["everyone"] } else { vec![] };
    let v = serde_json::json!({
        "content": content,
        "allowed_mentions": { "parse": parse },
        "embeds": [{
            "title": util::truncate(&util::defang(&a.title), 250),
            "description": util::truncate(&util::defang(&a.body), 3900),
            "color": a.sev.color(),
            "timestamp": util::rfc3339(util::now()),
            "footer": { "text": node }
        }]
    });
    v.to_string()
}

fn batch_alert(b: &Batch) -> Alert {
    let n = b.lines.len();
    let wave = b.wave > 0 && n as u32 >= b.wave;
    let sev = if wave { Sev::Crit } else { b.sev };
    let mut title = if n > 1 {
        format!("{} ({}x)", b.title, n)
    } else {
        b.title.clone()
    };
    if wave {
        title = format!("Welle: {title}");
    }
    let mut body: Vec<String> = b.lines.iter().take(15).map(|l| format!("- {l}")).collect();
    if n > 15 {
        body.push(format!("... und {} weitere", n - 15));
    }
    Alert::new(sev, &b.channel, title, body.join("\n"))
}

impl Worker {
    fn new(cfg: Arc<Config>) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build()
            .into();
        let spool_path = format!("{}/spool.json", cfg.state_dir);
        let spool = std::fs::read_to_string(&spool_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Worker {
            cfg,
            agent,
            last: HashMap::new(),
            last_post: HashMap::new(),
            batches: HashMap::new(),
            spool,
            spool_path,
        }
    }

    fn run(&mut self, rx: mpsc::Receiver<Alert>) {
        let mut next_retry = Instant::now() + Duration::from_secs(60);
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(a) => self.handle(a),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            self.flush();
            if Instant::now() >= next_retry {
                self.retry_spool();
                next_retry = Instant::now() + Duration::from_secs(60);
            }
        }
    }

    fn handle(&mut self, a: Alert) {
        if !a.key.is_empty() {
            let cd = Duration::from_secs(if a.cooldown > 0 {
                a.cooldown
            } else {
                self.cfg.dedup_secs
            });
            let now = Instant::now();
            if let Some(t) = self.last.get(&a.key) {
                if now.duration_since(*t) < cd {
                    return;
                }
            }
            self.last.insert(a.key.clone(), now);
            if self.last.len() > 4096 {
                self.last
                    .retain(|_, t| now.duration_since(*t) < Duration::from_secs(86400));
            }
        }
        if let Some(name) = a.batch.clone() {
            let line = util::truncate(a.body.lines().next().unwrap_or(""), 200);
            let b = self.batches.entry(name).or_insert_with(|| Batch {
                first: Instant::now(),
                window: if a.window > 0 { a.window } else { 60 },
                wave: a.wave,
                channel: a.channel.clone(),
                title: a.title.clone(),
                sev: a.sev,
                lines: vec![],
            });
            if a.sev > b.sev {
                b.sev = a.sev;
            }
            if b.lines.len() < 500 {
                b.lines.push(line);
            }
            return;
        }
        self.deliver(a);
    }

    fn flush(&mut self) {
        let due: Vec<String> = self
            .batches
            .iter()
            .filter(|(_, b)| b.first.elapsed() >= Duration::from_secs(b.window))
            .map(|(k, _)| k.clone())
            .collect();
        for k in due {
            if let Some(b) = self.batches.remove(&k) {
                self.deliver(batch_alert(&b));
            }
        }
    }

    fn deliver(&mut self, a: Alert) {
        if !self.post(&a) {
            if self.spool.len() >= 200 {
                self.spool.remove(0);
            }
            self.spool.push(a);
            self.save_spool();
        }
    }

    fn retry_spool(&mut self) {
        let mut changed = false;
        while !self.spool.is_empty() {
            let a = self.spool[0].clone();
            if self.post(&a) {
                self.spool.remove(0);
                changed = true;
            } else {
                break;
            }
        }
        if changed {
            self.save_spool();
        }
    }

    fn save_spool(&self) {
        if let Ok(s) = serde_json::to_string(&self.spool) {
            let _ = std::fs::write(&self.spool_path, s);
        }
    }

    fn post(&mut self, a: &Alert) -> bool {
        let ch = if self.cfg.webhooks.contains_key(&a.channel) {
            a.channel.clone()
        } else {
            "general".to_string()
        };
        let url = match self.cfg.webhooks.get(&ch) {
            Some(u) => u.clone(),
            None => return true,
        };
        let body = payload(a, &self.cfg.node);
        if self.cfg.dry_run {
            println!("[dry-run:{ch}] {body}");
            return true;
        }
        if let Some(t) = self.last_post.get(&ch) {
            let el = t.elapsed();
            if el < Duration::from_millis(1200) {
                sleep(Duration::from_millis(1200) - el);
            }
        }
        for attempt in 0..3u64 {
            let r = self
                .agent
                .post(&url)
                .header("Content-Type", "application/json")
                .send(body.as_str());
            self.last_post.insert(ch.clone(), Instant::now());
            match r {
                Ok(resp) => {
                    let st = resp.status().as_u16();
                    if (200..300).contains(&st) {
                        return true;
                    }
                    if st == 429 {
                        let wait = resp
                            .headers()
                            .get("retry-after")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(2.0);
                        sleep(Duration::from_secs_f64(wait.clamp(0.5, 30.0) + 0.5));
                        continue;
                    }
                    if st >= 500 {
                        sleep(Duration::from_secs(2 * (attempt + 1)));
                        continue;
                    }
                    eprintln!("discord {st} on channel {ch}, alert dropped");
                    return true;
                }
                Err(e) => {
                    eprintln!("discord post failed: {e}");
                    sleep(Duration::from_secs(2 * (attempt + 1)));
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crit_pings_everyone_only_then() {
        let c = payload(&Alert::new(Sev::Crit, "general", "t", "b"), "n1");
        let w = payload(&Alert::new(Sev::Warn, "general", "t", "b"), "n1");
        assert!(c.contains("\"content\":\"@everyone\""));
        assert!(c.contains("\"parse\":[\"everyone\"]"));
        assert!(w.contains("\"content\":\"\""));
        assert!(w.contains("\"parse\":[]"));
    }

    #[test]
    fn payload_limits_and_defangs() {
        let long = "x".repeat(10000);
        let p = payload(&Alert::new(Sev::Info, "general", "@everyone", long), "n1");
        let v: serde_json::Value = serde_json::from_str(&p).unwrap();
        assert!(v["embeds"][0]["description"].as_str().unwrap().chars().count() <= 3900);
        assert!(!v["embeds"][0]["title"].as_str().unwrap().contains("@everyone"));
    }

    #[test]
    fn wave_escalates_batch() {
        let mk = |n: usize| Batch {
            first: Instant::now(),
            window: 60,
            wave: 5,
            channel: "security".into(),
            title: "Bans".into(),
            sev: Sev::Warn,
            lines: vec!["a".into(); n],
        };
        assert_eq!(batch_alert(&mk(4)).sev, Sev::Warn);
        let w = batch_alert(&mk(5));
        assert_eq!(w.sev, Sev::Crit);
        assert!(w.title.starts_with("Welle"));
        assert!(batch_alert(&mk(20)).body.contains("und 5 weitere"));
    }
}
