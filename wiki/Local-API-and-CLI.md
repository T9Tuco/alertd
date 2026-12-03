# Local API and CLI

## http endpoints
the server is `tiny_http` with four worker threads. every request body is read up to 256 KB.

| method and path | who may call | what it does |
|---|---|---|
| `GET /health` | anyone with the header `X-Alertd-Token` | answers `ok` with 200, 403 without the right token |
| `POST /event` | loopback only | queue one alert, body is an `Alert` as json |
| `POST /crowdsec` | loopback only | queue crowdsec alerts, body is one alert object or an array |

calls to `/event` or `/crowdsec` from another address get 403. everything else is 404. the loopback check uses the peer address of the connection, not a header, so it cannot be spoofed from outside.

### raising an alert from a script
```
curl -s -X POST http://127.0.0.1:9877/event \
  -H 'Content-Type: application/json' \
  -d '{"sev":"warn","channel":"general","title":"backup copy slow","body":"took 40 minutes"}'
```
fields: `sev` (`info`, `ok`, `warn`, `crit`), `channel`, `title`, `body`, and optionally `key`, `cooldown`, `batch`, `window`, `wave`. missing fields get defaults, so `title` and `body` are enough for a quiet general message. a `crit` pings.

### the crowdsec body
the parser reads these fields of each alert:
- `scenario`
- `source.ip`, or `source.value` as a fallback
- `source.cn` for the country, optional

## command line
```
alertd
alertd mail
alertd send <info|ok|warn|crit> <channel> <title> <body>
alertd check-config [path]
```
| command | what it does |
|---|---|
| `alertd` | start the daemon |
| `alertd mail` | read a mail from stdin and send it to the local endpoint. exit 75 on failure so postfix retries |
| `alertd send` | send one alert through the local endpoint, exit 1 on failure |
| `alertd check-config` | parse the config and print node name, number of webhooks and peer |

`mail` and `send` talk to the running daemon, they do not read the config. that matters for `mail`: postfix runs the alias pipe as an unprivileged user, and the config is mode 600.

### examples
```
alertd send crit general "restore test" "this one pings"
alertd send info backup "manual note" "quiet message"
printf 'Subject: hello\n\nbody\n' | alertd mail
alertd check-config /tmp/test.toml
```
