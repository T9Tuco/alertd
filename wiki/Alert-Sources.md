# Alert Sources

## journal (`journal.rs`)
the journal thread starts `journalctl -f -n 0 -o json --output-fields=MESSAGE,SYSLOG_IDENTIFIER` and reads it line by line. `-n 0` means only new lines. when the process exits, it is started again after 5 seconds.

a cheap substring check runs before any json parsing: the line must contain `sshd`, `pveproxy`, `pvedaemon` or `kernel`. almost every line is dropped there, which keeps the cpu cost near zero.

then `classify(ident, msg)` decides by `SYSLOG_IDENTIFIER`.

### ssh (`sshd`, `sshd-session`)
`parse_ssh` understands three message shapes:
- `Accepted <method> for <user> from <ip> port ...`
- `Failed <method> for [invalid user] <user> from <ip> ...`
- `Invalid user <user> from <ip> ...`

| event | ip | result |
|---|---|---|
| accepted | private, loopback, link local or tailscale (100.64.0.0/10) | `info`, batch `ssh-lan`, 10 minutes |
| accepted | anything else | `crit`, `SSH Login von extern` |
| failed | any | `warn`, batch `ssh-fail`, 5 minutes |

`util::is_local_ip` is the one function that defines "inside". it covers rfc1918, loopback, link local, the tailscale range, and the ipv6 equivalents.

### proxmox web interface (`pvedaemon`, `pveproxy`)
- `successful auth for user 'x'` becomes `info`, batch `pve-login`, 5 minutes
- `authentication failure; rhost=<ip> user=<u>`: from the lan it is `warn`, batch `pve-fail`. from outside it is `crit`, key `pvefail:<ip>`, cooldown one hour

### kernel
| patterns | alert |
|---|---|
| `Out of memory`, `Killed process` | `crit`, `OOM-Killer aktiv`, key `kern-oom`, cooldown 6 hours |
| `I/O error`, `EXT4-fs error`, `Remounting filesystem read-only`, `BTRFS error`, `Machine check`, `Hardware Error` | `crit`, `Kernel Disk/IO-Fehler`, key `kern-io`, cooldown 6 hours |

the long cooldown is deliberate. a dying disk can log thousands of errors per minute, and one ping per six hours is enough.

## the poller (`poll.rs`)
the main thread runs `Poller::run`. it sleeps 60 seconds between ticks and runs the checks that are due on this tick.

| check | every | command |
|---|---|---|
| guests, node disk and ram, storages | tick | `pvesh get /cluster/resources` |
| quorum | tick | `pvesh get /cluster/status` |
| failed units | 5 ticks | `systemctl --failed` |
| smart and temperature | 360 ticks (6 hours), first after 5 minutes | `smartctl --scan -j`, then `smartctl -H -A -j -n standby` per disk |
| backups | 10 ticks, only if `check_backups` | `pvesh get /nodes/<node>/tasks --typefilter vzdump` |
| daily report | tick, once per day after `digest_hour` | none |

every command runs through `util::run`, which wraps it in `timeout`, so a stuck `pvesh` cannot freeze the loop.

### guests
only guests of this node are looked at. a guest counts as watched once it has been seen running, and that fact is saved in `state.json`. so a container you never start never alerts.

- running: remember it. if it was marked as alerted, send an `ok` recovery
- not running and watched: remember since when. after `down_grace_secs` (default 120) send one `crit`
- the alerted mark prevents repeats until the guest runs again

### thresholds with hysteresis
disk, ram, storage and temperature use one function:

```rust
pub fn level_for(cur: u8, pct: f64, warn: f64, crit: f64) -> u8 {
    if pct >= crit || (cur == 2 && pct >= crit - 3.0) {
        2
    } else if pct >= warn || (cur >= 1 && pct >= warn - 5.0) {
        1
    } else {
        0
    }
}
```
a level goes up at the threshold, but goes down only after falling a few points below it (3 below crit, 5 below warn). a value hovering at 90 percent does not flap. the poller keeps the current level per key in memory and sends a message only when the level changes: level 2 is `crit`, level 1 is `warn`, back to 0 is an `ok` recovery.

| what | warn | crit |
|---|---|---|
| node root disk | 80 | 90 |
| storage | 80 | 90 |
| node ram | 90 | 97 |
| temperature, nvme | 70 | 80 |
| temperature, other disks | 50 | 60 |

### smart
`smartctl --scan -j` lists the disks with their device type, for example `sat` for usb bridges. each disk is queried with `-n standby`, so a sleeping disk is skipped instead of being woken up. `smart_status.passed == false` raises a `crit` flag, a later pass sends the recovery. temperature goes through the same threshold function.

### quorum
`/cluster/status` has an entry of type `cluster` with a `quorate` field. two ticks in a row at 0 raise `Cluster ohne Quorum`, the first tick back at 1 sends the recovery. one tick is ignored to survive short hiccups.

### backups
the daemon reads the finished `vzdump` tasks of its own node.
- the first run only records the newest end time, so old history is never alerted
- a new task with status `OK` counts as success
- status starting with `WARNINGS` counts as success and also sends a `warn` to the backup channel
- any other status sends a `crit` `Backup fehlgeschlagen` with the status text
- if the last success is older than `backup_stale_hours` (default 30), one `crit` `Backup ausgeblieben` is sent, and a green message follows with the next good backup

this needs no vzdump hook, so a job that crashes before any hook runs is still seen.

### daily report
once per day after `digest_hour` the general channel gets a short `info` message: guests running, root disk percent, number of failed units. with `check_backups` the backup channel gets the number of good jobs in the last 24 hours. a quiet channel plus this message every morning means the daemon is alive.

## the peer check (`peer.rs`)
every 30 seconds the thread asks `<peer>/health` with the header `X-Alertd-Token`. six failures in a row, so about three minutes, send one `crit` that the other node or its alertd is unreachable. the first success afterwards sends a green message. nothing runs when `peer` is empty.

this is what makes the setup safe against a silent death: each node is watched by the other one.

## crowdsec (`http.rs`)
crowdsec's http plugin posts the alerts as json. the plugin format `{{.|toJson}}` sends the model as is, and `crowdsec_alerts` reads `scenario`, `source.ip` and `source.cn`.

- a scenario containing one of `priority_scenarios` (default `ssh`, `vaultwarden`, `proxmox`, `pve`, compared case insensitive) becomes an individual `crit` with key `ban:<ip>:<scenario>`
- every other ban becomes a `warn` line in the `crowdsec` batch with the wave threshold from the config

## root mail (`main.rs`)
`alertd mail` reads a mail from stdin, up to 64 KB. it takes `Subject` as title, `From` and up to 1500 characters of the body as description, and posts it to the local endpoint. the key is `mail:<subject>` so a cron job that fails every minute does not flood.

if the subject contains `smart` and the body contains `FAILED`, `Prefailure`, `Offline uncorrectable` or `Currently unreadable`, the alert is `crit`. everything else is a silent `info` in the general channel. on failure the command exits with 75 (`EX_TEMPFAIL`), so postfix keeps the mail and retries.
