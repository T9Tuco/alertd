# Architecture

## the shape
alertd is one process with a handful of threads. every thread that finds something to report builds an `Alert` and calls `Sender::send`. that is a channel into one worker thread. nothing else talks to discord.

```
journalctl -f ──► journal thread ─┐
pvesh, smartctl, systemctl ─► poll loop (main thread) ─┤
peer /health ─► peer thread ─┤
POST /event, /crowdsec ─► 4 http threads ─┤
                                  ▼
                            mpsc channel
                                  ▼
                         sender thread ──► discord webhooks
                                  │
                                  └──► spool.json when discord is down
```

## threads
| thread | file | job |
|---|---|---|
| main | `poll.rs` | wakes every 60 seconds and runs the checks that are due |
| journal | `journal.rs` | runs `journalctl -f -o json` and classifies lines, restarts it if it exits |
| peer | `peer.rs` | asks the other node's `/health` every 30 seconds |
| http x4 | `http.rs` | serve the local endpoints, each thread blocks in `recv()` |
| sender | `sender.rs` | the only owner of discord, dedup state, batches and the spool |

there is no async runtime. everything blocks, and every blocking call has a timeout. that keeps the memory around 4 MB and the code easy to read.

## module map
| module | what lives there |
|---|---|
| `main.rs` | argument parsing, the `mail` and `send` subcommands, thread start up |
| `config.rs` | the `Config` struct, defaults, `load()` |
| `model.rs` | `Alert` and `Sev`, plus the small builder methods `key`, `cooldown`, `batch` |
| `sender.rs` | queue worker, payload building, batching, rate limit, spool |
| `http.rs` | `route()`, the crowdsec parser, the thread pool |
| `journal.rs` | `parse_ssh()` and `classify()` |
| `poll.rs` | `Poller` with all state and every check |
| `peer.rs` | the node to node heartbeat |
| `util.rs` | time formatting, truncation, ip classification, running commands with a timeout |

## the Alert value
```rust
pub struct Alert {
    pub sev: Sev,
    pub channel: String,
    pub title: String,
    pub body: String,
    pub key: String,
    pub batch: Option<String>,
    pub wave: u32,
    pub window: u64,
    pub cooldown: u64,
}
```
- `sev` is `info`, `ok`, `warn` or `crit`. the order matters, it is used to pick the highest severity of a batch
- `channel` is `general`, `security` or `backup`. an unknown channel falls back to `general`
- `key` turns on dedup. empty means "always send"
- `cooldown` overrides the default dedup time for this alert, in seconds
- `batch`, `window` and `wave` turn on batching, see [Sender Pipeline](Sender-Pipeline.md)

the same struct is the json body of `POST /event`, so anything that can call curl can raise an alert.

## state on disk
| file | owner | content |
|---|---|---|
| `/var/lib/alertd/state.json` | poller | guests seen running, guests already alerted, last backup times, last report day |
| `/var/lib/alertd/spool.json` | sender | alerts discord did not accept, at most 200 |

both are plain json and safe to delete. deleting `state.json` only means a guest that is already down is forgotten until it runs again.

## why this shape
- one sender thread makes rate limiting trivial: there is exactly one place that talks to discord
- sources stay dumb. they do not know about webhooks, retries or pings
- severity is the only switch for pings, so reviewing "who can wake me up" means grepping for `Sev::Crit`
