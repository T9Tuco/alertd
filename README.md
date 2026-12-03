# alertd
you have a proxmox cluster and a discord server. proxmox wants to tell you things by email, which you read never. so you pile up bash scripts that curl a webhook, and one night a scanner bans 200 ips in a minute and your phone pings 200 times, discord rate limits the lot and the one alert that mattered is gone.

alertd is one small rust daemon per node that watches the boring stuff, decides what deserves a ping, and posts embeds to discord. about 4 MB of ram, one binary, no database.

[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-2021-orange.svg)](https://www.rust-lang.org)
[![Docker](https://img.shields.io/badge/docker-no-lightgrey.svg)](#install)

## what it does
- tails the journal for ssh and proxmox web logins, failed logins, oom kills and disk or i/o errors in the kernel log
- polls the cluster api for guests that stopped running, root disk, ram and storage usage, quorum and failed systemd units
- reads smart health and temperature through smartctl every 6 hours, and skips disks that are asleep
- watches the backup task list: a failed job alerts right away, a job that never ran alerts after 30 hours
- takes crowdsec bans over a local http endpoint and root mail through a pipe alias
- sends a short daily report, so silence means fine and not dead
- the two nodes ping each other, so a dead node or a dead daemon does not stay quiet

## when it pings @everyone
only `crit` pings. everything else is a silent embed in the right channel.

| ping | silent |
|---|---|
| guest down for 2 minutes, disk 90 %, ram 97 %, smart failed, quorum lost | logins from the lan, grouped every 10 minutes |
| backup failed or overdue | disk 80 %, backup with warnings, failed units |
| oom kill, kernel i/o error | failed logins, single crowdsec bans |
| login from outside the lan, ban on ssh or proxmox, 5 bans in a minute | daily report, mail from cron and apt |
| the other node stopped answering | recoveries, in green |

## how it works
one process, a few threads. sources push alerts into a queue, one sender thread owns discord.

- dedup: a key plus a cooldown, so a flapping disk is one message and not forty
- batching: bans and failed logins collect for a minute, then go out as one embed, escalated to `crit` when the count crosses a threshold
- rate limit: about one message per second per channel, `Retry-After` is honoured on 429
- spool: if discord is down, alerts are written to disk and retried every minute
- mentions: `allowed_mentions` is set on every message, so a hostile username cannot ping anyone, and `@everyone` inside text is defanged

## the part you should read first
alertd runs as root, because it calls `pvesh`, `smartctl` and `journalctl`. it listens on one port in your lan. `/health` needs the shared token, `/event` and `/crowdsec` accept loopback only. the config holds your webhook urls, keep it at mode 600 and never paste a webhook url anywhere, whoever has it can post in your channel.

the node to node check and the token travel over plain http, so this is for a trusted lan only, not for the internet. the alert texts are in german because that is who reads them here, they live in `poll.rs`, `journal.rs` and `http.rs` if you want to translate them.

it is young and written for one homelab with two nodes. thresholds are my guesses. the poller assumes a guest that was running and is now stopped is a problem, so a container you stop on purpose alerts once. no warranty.

## how it is built
plain rust, no async runtime. `ureq` with rustls for discord, `tiny_http` for the local endpoint, `serde` and `toml` for the rest, and `journalctl -f -o json` as the log source, so there is no libsystemd.

- `sender` queue, dedup, batching, rate limit, spool
- `http` the local endpoint and the crowdsec parser
- `journal` log line classification
- `poll` cluster, disk, smart and backup checks
- `peer` the node to node heartbeat

## install
you need a recent rust toolchain on any debian 13 machine, the same release as the nodes.

```
cargo build --release
cargo test
./deploy/install.sh
```

then edit `/etc/alertd/config.toml`, run `alertd check-config` and `systemctl restart alertd`. do this on every node, each node points `peer` at the other.

point crowdsec at it by setting the plugin url to `http://127.0.0.1:9877/crowdsec` and the format to `{{.|toJson}}`. for root mail, put `root: root, "|/usr/local/bin/alertd mail"` in `/etc/aliases` and run `newaliases`. to send a manual message use `alertd send crit general "title" "text"`.

| key | default | what it does |
|---|---|---|
| `listen` | `0.0.0.0:9877` | address of the local endpoint |
| `token` | empty | shared secret for `/health`, same on both nodes |
| `peer` | empty | url of the other node's alertd |
| `check_backups` | `false` | watch the backup task list |
| `backup_stale_hours` | `30` | hours without a good backup before an alert |
| `digest_hour` | `8` | hour of the daily report |
| `down_grace_secs` | `120` | how long a guest may be down before an alert |
| `wave_threshold` | `5` | bans per minute that count as a wave |
| `dedup_secs` | `900` | default cooldown for keyed alerts |
| `ignore_guests` | empty | vmids to skip |
| `dry_run` | `false` | print payloads instead of posting |

## docs
the code is explained piece by piece in the [wiki](wiki/Home.md): [architecture](wiki/Architecture.md), [sender pipeline](wiki/Sender-Pipeline.md), [alert sources](wiki/Alert-Sources.md), [alert reference](wiki/Alert-Reference.md), [configuration](wiki/Configuration.md), [local api and cli](wiki/Local-API-and-CLI.md), [install and operate](wiki/Install-and-Operate.md) and [development](wiki/Development.md).

## credits
the idea that alerts should be rare comes from every pager rotation that ever burned someone out. discord embeds, rate limit headers and `allowed_mentions` are documented by discord.

## license
MIT, see [LICENSE](LICENSE).
