# My Remote Servers

SSH administration module for Minos. It stores server definitions in SQLite, keeps passwords in the operating-system keychain, and performs all remote operations in Rust through `russh`/`russh-sftp`.

## Features

- Server list with add, edit, delete, ping and password storage.
- Connection sessions with host-key pinning in `known_hosts.json`.
- Live CPU, RAM and disk monitoring with a 60-sample chart.
- Remote file browser, folder creation, server-side copy, chunked upload/download with pause/cancel and SHA-256 verification.
- Remote processes and services.
- TCP port check, ping and interface inventory.
- Interactive SSH terminal with `xterm.js`.
- Backups stored locally with non-overwriting restore.
- Conservative temporary-file cleanup limited to known paths inside the remote home.
- Session/event history with TXT export and reports.

## Storage

Data is written under the Minos app data directory:

- `my-remote-servers/remote-servers.sqlite`
- `my-remote-servers/backups/<backup-id>/`
- `known_hosts.json` for SSH host keys

Passwords are never written to SQLite or logs. On systems without a keychain, the module asks for the password on each connection and does not persist it.

## Development

The module is discovered automatically by `src/apps/registry.ts` because its folder, manifest id and i18n namespace are all `my-remote-servers`.
