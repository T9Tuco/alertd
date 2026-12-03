# Alert Reference

every alert alertd can send. `ping` means `@everyone`, which only `crit` does.

## critical (ping)
| title | channel | trigger | repeat control |
|---|---|---|---|
| `Gast down: <name> (<id>)` | general | a guest seen running is not running for `down_grace_secs` | once until it runs again |
| `Root-Disk <node> kritisch` | general | node root disk at 90 percent | level change only |
| `Storage <name> kritisch` | general | storage at 90 percent | level change only |
| `RAM <node> kritisch` | general | node ram at 97 percent | level change only |
| `SMART-Fehler <dev>` | general | smartctl reports a failed health check | flag, once |
| `Temperatur <dev> kritisch` | general | 80 (nvme) or 60 (other) degrees | level change only |
| `Cluster ohne Quorum` | general | `quorate` is 0 for two ticks | once |
| `Backup fehlgeschlagen` | backup | a vzdump task ended with an error | one per task |
| `Backup ausgeblieben` | backup | no good backup for `backup_stale_hours` | once |
| `OOM-Killer aktiv` | general | kernel oom message | cooldown 6 hours |
| `Kernel Disk/IO-Fehler` | general | kernel i/o or filesystem error | cooldown 6 hours |
| `SSH Login von extern` | security | accepted ssh login from a non local ip | none |
| `Proxmox Login-Fehlschlag von extern` | security | failed web login from a non local ip | cooldown 1 hour per ip |
| `CrowdSec Ban: <scenario>` | security | ban whose scenario matches `priority_scenarios` | cooldown per ip and scenario |
| `Welle: CrowdSec Bans (Nx)` | security | at least `wave_threshold` bans in one batch window | one per window |
| `<peer> nicht erreichbar` | general | peer check failed six times | once |
| any mail with `SMART` and a failure word | general | `alertd mail` | cooldown by subject |

## warnings (no ping)
| title | channel | trigger |
|---|---|---|
| `Root-Disk <node> hoch` | general | 80 percent |
| `Storage <name> hoch` | general | 80 percent |
| `RAM <node> hoch` | general | 90 percent |
| `Temperatur <dev> hoch` | general | 70 (nvme) or 50 (other) degrees |
| `Systemd-Units fehlgeschlagen` | general | a new failed unit, batched for 60 seconds |
| `Backup mit Warnungen` | backup | a vzdump task finished with `WARNINGS` |
| `SSH Fehlversuche` | security | failed ssh logins, batched for 5 minutes |
| `Proxmox Login-Fehlschlaege` | security | failed web logins from the lan, batched for 5 minutes |
| `CrowdSec Bans` | security | bans below the wave threshold, batched for 60 seconds |

## recoveries (green)
`Gast wieder online`, `... wieder normal`, `SMART wieder ok`, `Quorum wiederhergestellt`, `Backup wieder aktuell`, `<peer> wieder erreichbar`.

## info (silent)
| title | channel | trigger |
|---|---|---|
| `alertd gestartet auf <node>` | general | daemon start, cooldown 5 minutes |
| `alertd Tagesbericht <node>` | general | once per day |
| `Backup Tagesbericht <node>` | backup | once per day, only with `check_backups` |
| `SSH Logins (LAN)` | security | accepted ssh logins from inside, batched for 10 minutes |
| `Proxmox WebUI Logins` | security | successful web logins, batched for 5 minutes |
| mail subject | general | any other root mail, cooldown by subject |

## changing who gets pinged
the ping rule is one line: severity `crit`. to make something quieter, change its `Sev::Crit` to `Sev::Warn` at the place that builds the alert. to make something louder, do the opposite. `grep -n "Sev::Crit" src` lists every place that can wake someone up.
