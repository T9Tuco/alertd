# Development

## layout
```
src/
  main.rs      arguments, mail and send commands, start up
  config.rs    Config and load()
  model.rs     Alert and Sev
  sender.rs    the worker: dedup, batches, rate limit, post, spool
  http.rs      local endpoints and the crowdsec parser
  journal.rs   ssh parsing and log classification
  poll.rs      cluster checks and daily report
  peer.rs      node to node heartbeat
  util.rs      time, truncation, ip classes, command runner
deploy/        unit file, example config, install script
```

## tests
```
cargo test --locked
```
12 unit tests cover the parts that are easy to get wrong:

| test | what it protects |
|---|---|
| `rfc3339_epoch_and_leap` | the hand written date formatting, including a leap day |
| `truncate_is_char_safe` | cutting text never splits a multi byte character |
| `local_ips` | what counts as inside, including the tailscale range edge |
| `defang_mentions` | `@everyone` in text is neutralised |
| `crit_pings_everyone_only_then` | only `crit` produces a ping and a non empty `allowed_mentions` |
| `payload_limits_and_defangs` | embed limits and mention defanging in the real payload |
| `wave_escalates_batch` | below the threshold a batch stays `warn`, at it becomes `crit` and gets the `Welle:` title |
| `ssh_parsing` | the three ssh message shapes, including `invalid user` |
| `classification` | external ssh is `crit`, lan ssh is batched, oom has its key, noise is ignored |
| `crowdsec_priority_and_batch` | priority scenarios ping alone, others are batched |
| `hysteresis` | the threshold function does not flap |
| `mail_parsing_and_smart_escalation` | subject parsing and the smart escalation |

the pure functions are tested directly. `classify`, `parse_ssh`, `level_for`, `crowdsec_alerts`, `batch_alert`, `payload` and `mail_alert` take plain values and return plain values, so tests need no mocks, no network and no system calls.

## trying it without discord
run a second instance with a throwaway config:

```toml
listen = "127.0.0.1:9878"
token = "testtoken"
state_dir = "/tmp/alertd-test"
dry_run = true
digest_hour = 0

[webhooks]
general = "http://invalid.example/g"
security = "http://invalid.example/s"
backup = "http://invalid.example/b"
```
```
ALERTD_CONFIG=/tmp/test.toml ./alertd
ALERTD_PORT=9878 ./alertd send crit general "test" "dry run"
logger -t sshd-session "Accepted publickey for root from 8.8.8.8 port 22 ssh2"
logger -t kernel "Out of memory: Killed process 1 (test)"
```
every payload is printed as `[dry-run:<channel>] {...}`. `logger` feeds the real journal, so the journal source is exercised end to end. use a different `state_dir` so the test does not touch the real state.

## how to add an alert to the poller
1. add a method on `Poller` that runs one command through `util::run` and parses the json
2. for a value with thresholds, call `self.level(key, label, pct, warn, crit, detail)`. it handles hysteresis and sends warn, crit and recovery for you
3. for a plain good or bad state, call `self.flag(key, bad, title_bad, title_ok, body)`
4. call the method from `run()` with a modulus on `self.tick`, so it runs at the interval you want
5. add the title to the [Alert Reference](Alert-Reference.md)

keys must be unique per thing being watched, include the node and the device or name.

## how to add a log rule
1. add a branch to `classify` in `journal.rs` for the `SYSLOG_IDENTIFIER`
2. if the identifier is new, add a substring of it to `markers` in `run`, otherwise the line is dropped before parsing
3. build the alert with a `key` and a long `cooldown` for noisy things, or with `batch` for things that come in groups
4. write a test that feeds a real log line to `classify`

## how to add a new source
any thread can hold a `Sender` clone and call `send(Alert)`. start it in `daemon()` in `main.rs` next to `journal::run` and `peer::run`. do not post to discord from a source.

## design decisions
- **blocking threads instead of async.** the load is a few events per minute. a runtime would cost memory and complexity for no gain
- **`journalctl -f -o json` instead of libsystemd.** one fewer native dependency, a trivial build, and the tool is on every host. the cost is one child process and a json parse per matching line
- **shelling out to `pvesh` and `smartctl`.** they are the supported interfaces and handle authentication and device quirks. every call has a timeout through `timeout`
- **one sender thread.** rate limits, retries and ordering live in one place
- **severity is the only ping switch.** no per alert ping flags, nothing to forget
- **edge triggered alerts.** the poller remembers levels and flags and only speaks on change, so it never repeats itself and never needs a cooldown
- **state in two small json files.** nothing to migrate, safe to delete
- **loopback only write endpoints.** the daemon trusts the machine it runs on and nothing else, the shared token only protects `/health`

## known limits
- thresholds and intervals are constants, not config
- the shared token is compared as a plain string and travels over http, fine for a trusted lan, not for the internet
- the poller watches guests of its own node only. a guest that migrates to the other node is seen as running there
- a guest stopped on purpose alerts once
- the discord texts are german
- there is no test for the thread wiring itself, only for the logic

## wiki publishing
the pages in `wiki/` are the source. a github action (`.github/workflows/wiki.yml`) copies them to the github wiki on every push that touches `wiki/`, removing the `.md` ending from links between pages on the way. edit the files in the repo, not in the github wiki, because the action overwrites the wiki with the repo content. the action can also be started by hand from the actions tab.

## releases
pushing a tag that starts with `v` runs `.github/workflows/release.yml`. it runs the tests, builds a static musl binary, packs it with `deploy/`, the readme and the license into `alertd-linux-x86_64.tar.gz`, adds a sha256 file and publishes a github release. a new release is one tag:

```
git tag v0.1.1
git push origin v0.1.1
```
the action can also be started by hand from the actions tab for an existing tag.
