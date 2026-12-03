# alertd wiki

alertd is one small rust daemon per proxmox node. it watches logs and the cluster api, decides what deserves attention, and posts discord embeds. only the really important ones ping `@everyone`.

this wiki explains the code piece by piece, so you can run it, change it, or rebuild the idea in another language.

## pages
- [Architecture](Architecture.md): the threads, the data flow and the module map
- [Sender Pipeline](Sender-Pipeline.md): dedup, batching, rate limit, retry, spool and the discord payload
- [Alert Sources](Alert-Sources.md): journal parsing, the poller, the peer check, crowdsec and mail
- [Alert Reference](Alert-Reference.md): every alert, its severity, channel, threshold and cooldown
- [Configuration](Configuration.md): every key of `config.toml` and every environment variable
- [Local API and CLI](Local-API-and-CLI.md): the http endpoints and the command line
- [Install and Operate](Install-and-Operate.md): building, deploying, crowdsec and mail wiring, upgrades, troubleshooting
- [Development](Development.md): tests, how to add a new alert, how to add a new source, design decisions

## the idea in four lines
1. sources turn events into `Alert` values and push them into one queue
2. one sender thread owns the discord side: dedup, batch, rate limit, retry, spool
3. severity decides the colour and whether there is a ping, nothing else does
4. the two nodes watch each other, so silence never means "the monitor died"

## numbers
- about 1,600 lines of rust including tests, 12 unit tests
- a 2 MB release binary, about 4 MB of resident memory per node
- no async runtime, no database, no libsystemd
