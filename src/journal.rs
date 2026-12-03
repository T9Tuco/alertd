use crate::config::Config;
use crate::model::{Alert, Sev};
use crate::sender::Sender;
use crate::util;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum Ssh {
    Accepted(String, String),
    Failed(String, String),
}

pub fn parse_ssh(msg: &str) -> Option<Ssh> {
    let words: Vec<&str> = msg.split_whitespace().collect();
    if words.first() == Some(&"Accepted") {
        let user = words.get(3)?;
        let ip = words.get(5)?;
        return Some(Ssh::Accepted(user.to_string(), ip.to_string()));
    }
    let failed = msg.starts_with("Failed ") || msg.starts_with("Invalid user ");
    if failed {
        let from = words.iter().position(|w| *w == "from")?;
        let ip = words.get(from + 1)?;
        let user = if msg.starts_with("Invalid user ") {
            words.get(2)?
        } else {
            let f = words.iter().position(|w| *w == "for")?;
            let mut i = f + 1;
            if words.get(i) == Some(&"invalid") {
                i += 2;
            }
            words.get(i)?
        };
        return Some(Ssh::Failed(user.to_string(), ip.to_string()));
    }
    None
}

fn between<'a>(s: &'a str, start: &str, end: char) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let rest = &s[i..];
    let j = rest.find(end).unwrap_or(rest.len());
    Some(&rest[..j])
}

pub fn classify(_cfg: &Config, ident: &str, msg: &str) -> Option<Alert> {
    match ident {
        "sshd" | "sshd-session" => match parse_ssh(msg)? {
            Ssh::Accepted(user, ip) => {
                if util::is_local_ip(&ip) {
                    Some(
                        Alert::new(Sev::Info, "security", "SSH Logins (LAN)", format!("{user} von {ip}"))
                            .batch("ssh-lan", 600, 0),
                    )
                } else {
                    Some(Alert::new(
                        Sev::Crit,
                        "security",
                        "SSH Login von extern",
                        format!("Benutzer `{user}` von `{ip}`"),
                    ))
                }
            }
            Ssh::Failed(user, ip) => Some(
                Alert::new(Sev::Warn, "security", "SSH Fehlversuche", format!("{user} von {ip}"))
                    .batch("ssh-fail", 300, 0),
            ),
        },
        "pvedaemon" | "pveproxy" => {
            if msg.contains("successful auth for user '") {
                let user = between(msg, "successful auth for user '", '\'')?;
                return Some(
                    Alert::new(Sev::Info, "security", "Proxmox WebUI Logins", user.to_string())
                        .batch("pve-login", 300, 0),
                );
            }
            if msg.contains("authentication failure; rhost=") {
                let rhost = between(msg, "rhost=", ' ')?;
                let user = between(msg, "user=", ' ').unwrap_or("?");
                let sev = if util::is_local_ip(rhost) { Sev::Warn } else { Sev::Crit };
                if sev == Sev::Crit {
                    return Some(
                        Alert::new(
                            Sev::Crit,
                            "security",
                            "Proxmox Login-Fehlschlag von extern",
                            format!("`{user}` von `{rhost}`"),
                        )
                        .key(format!("pvefail:{rhost}"))
                        .cooldown(3600),
                    );
                }
                return Some(
                    Alert::new(Sev::Warn, "security", "Proxmox Login-Fehlschlaege", format!("{user} von {rhost}"))
                        .batch("pve-fail", 300, 0),
                );
            }
            None
        }
        "kernel" => {
            let oom = ["Out of memory", "Killed process"];
            let io = [
                "I/O error",
                "EXT4-fs error",
                "Remounting filesystem read-only",
                "BTRFS error",
                "Machine check",
                "Hardware Error",
            ];
            if oom.iter().any(|p| msg.contains(p)) {
                return Some(
                    Alert::new(Sev::Crit, "general", "OOM-Killer aktiv", util::truncate(msg, 400))
                        .key("kern-oom")
                        .cooldown(21600),
                );
            }
            if io.iter().any(|p| msg.contains(p)) {
                return Some(
                    Alert::new(Sev::Crit, "general", "Kernel Disk/IO-Fehler", util::truncate(msg, 400))
                        .key("kern-io")
                        .cooldown(21600),
                );
            }
            None
        }
        _ => None,
    }
}

pub fn run(cfg: Arc<Config>, tx: Sender) {
    let markers = ["sshd", "pveproxy", "pvedaemon", "kernel"];
    loop {
        let child = Command::new("journalctl")
            .args(["-f", "-n", "0", "-o", "json", "--output-fields=MESSAGE,SYSLOG_IDENTIFIER"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(out) = child.stdout.take() {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if !markers.iter().any(|m| line.contains(m)) {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    let (Some(ident), Some(msg)) =
                        (v["SYSLOG_IDENTIFIER"].as_str(), v["MESSAGE"].as_str())
                    else {
                        continue;
                    };
                    if let Some(a) = classify(&cfg, ident, msg) {
                        tx.send(a);
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_parsing() {
        assert_eq!(
            parse_ssh("Accepted publickey for root from 192.168.68.5 port 5000 ssh2"),
            Some(Ssh::Accepted("root".into(), "192.168.68.5".into()))
        );
        assert_eq!(
            parse_ssh("Failed password for invalid user bob from 1.2.3.4 port 22 ssh2"),
            Some(Ssh::Failed("bob".into(), "1.2.3.4".into()))
        );
        assert_eq!(
            parse_ssh("Invalid user admin from 9.9.9.9 port 1234"),
            Some(Ssh::Failed("admin".into(), "9.9.9.9".into()))
        );
        assert_eq!(parse_ssh("Connection closed by 1.1.1.1"), None);
    }

    #[test]
    fn classification() {
        let cfg = Config::default();
        let ext = classify(&cfg, "sshd-session", "Accepted password for root from 8.8.8.8 port 1 ssh2").unwrap();
        assert_eq!(ext.sev, Sev::Crit);
        let lan = classify(&cfg, "sshd", "Accepted publickey for root from 10.0.0.2 port 1 ssh2").unwrap();
        assert_eq!(lan.sev, Sev::Info);
        assert!(lan.batch.is_some());
        let oom = classify(&cfg, "kernel", "Out of memory: Killed process 123 (java)").unwrap();
        assert_eq!(oom.key, "kern-oom");
        assert!(classify(&cfg, "kernel", "eth0: link up").is_none());
        let pv = classify(&cfg, "pvedaemon", "authentication failure; rhost=8.8.4.4 user=root@pam msg=x").unwrap();
        assert_eq!(pv.sev, Sev::Crit);
        let ok = classify(&cfg, "pvedaemon", "successful auth for user 'root@pam'").unwrap();
        assert_eq!(ok.sev, Sev::Info);
    }
}
