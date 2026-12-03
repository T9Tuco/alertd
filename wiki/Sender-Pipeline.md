# Sender Pipeline

everything in `sender.rs`. one worker thread receives alerts from a channel and is the only code that talks to discord.

## the loop
```rust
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
```
once a second, even when nothing arrives, it flushes batches that are due and retries the spool when a minute has passed. the thread ends only when every sender handle is dropped.

## step 1: dedup
an alert with a non empty `key` is checked against a map of `key -> last sent`. if the last send is younger than the cooldown, the alert is dropped.

- the cooldown is `alert.cooldown` when set, else `dedup_secs` (default 900)
- the timestamp is stored when an alert passes, so a steady stream is let through once per cooldown
- when the map grows past 4096 entries, entries older than a day are removed
- alerts without a key are never deduped. recoveries and edge triggered poller alerts have no key on purpose

keys in use: `ban:<ip>:<scenario>`, `pvefail:<ip>`, `kern-oom`, `kern-io`, `mail:<subject>`, `start`.

## step 2: batching
an alert with `batch = Some(name)` does not go out. it is added to a batch with that name.

```rust
struct Batch {
    first: Instant,
    window: u64,
    wave: u32,
    channel: String,
    title: String,
    sev: Sev,
    lines: Vec<String>,
}
```
- the first alert of a batch decides channel, title, window and wave threshold
- every alert adds one line: the first line of its body, cut to 200 characters. a batch keeps at most 500 lines
- the batch severity is the highest severity seen
- once `window` seconds have passed since the first alert (default 60), the batch is flushed as one embed

on flush:
- the title gets a count, for example `CrowdSec Bans (17x)`
- if `wave > 0` and the line count reached `wave`, severity becomes `crit` and the title starts with `Welle:`. this is how a ban storm turns into exactly one ping
- the body lists the first 15 lines as a bullet list, followed by `... und N weitere`

batches in use: `crowdsec` (60 s, wave from config), `ssh-lan` (600 s), `ssh-fail` (300 s), `pve-login` (300 s), `pve-fail` (300 s), `units` (60 s).

## step 3: delivery
`deliver()` calls `post()`. when `post()` fails after its retries, the alert goes to the spool.

### post()
1. pick the channel. an unknown channel becomes `general`. if there is no `general` webhook either, the alert is dropped silently
2. build the json payload
3. in `dry_run` mode print it and stop
4. wait until 1.2 seconds have passed since the last post to the same channel
5. try up to three times:

| result | reaction |
|---|---|
| 2xx | done |
| 429 | read `Retry-After`, sleep that long (between 0.5 and 30 seconds, plus 0.5), try again |
| 5xx | sleep 2, 4, 6 seconds, try again |
| network error or timeout | the same backoff |
| other 4xx | log it and drop the alert, retrying a bad request is pointless |

the http agent has a 10 second global timeout, so a hung discord can never block the thread for long.

### the payload
```json
{
  "content": "@everyone",
  "allowed_mentions": { "parse": ["everyone"] },
  "embeds": [{
    "title": "...",
    "description": "...",
    "color": 15548997,
    "timestamp": "2026-12-03T09:01:01Z",
    "footer": { "text": "node1" }
  }]
}
```
- `content` is `@everyone` only for `crit`, else empty
- `allowed_mentions.parse` lists `everyone` only for `crit`, else it is empty. that stops any text from pinging, even if a hostile string slips into a body
- `@everyone` and `@here` inside title and body get a zero width space inserted
- the title is cut to 250 characters and the description to 3900, discord's limits are 256 and 4096
- colours: crit red `15548997`, warn yellow `16705372`, ok green `5763719`, info blurple `5793266`
- the timestamp is built without a date library, see `util::rfc3339`

## step 4: the spool
a failed alert is appended to a list, at most 200 entries, the oldest is dropped first. the list is written to `spool.json` after every change. once a minute the worker tries the head of the list, removes what succeeds, and stops at the first failure so the order is kept. after a restart the spool is loaded again.

## what this buys you
- a flapping disk sends one message per cooldown, not one per second
- a scanner banned 200 times sends one embed and one ping
- a discord outage delays alerts instead of losing them
- a hostile username cannot ping the channel
