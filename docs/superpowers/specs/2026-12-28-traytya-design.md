# TrayTya design

Agreed with the user on 28 December 2026.

## Why

A server that was started from a terminal or by an AI assistant stops when that terminal or session ends, and the user has to ask for it or start it again. One app should hold every dev and local server on the computer, for the user and for assistants alike.

## Goals

- Register a server: name, folder, command, port or address.
- Start, stop, restart, read logs. Servers outlive the window, the terminal and the assistant's session.
- A switch per server for "start at login". A separate one for the app's own tray icon.
- Scan what is already running, say what each thing is, sort by relevance, and take servers over: one, some, or every safe one.
- Each server has its own icon.
- An MCP server gives assistants the same list and the same actions.
- The window follows the desktop's Qt theme.
- Works on any Linux desktop with systemd, for anyone. Other systems can be added later.

## Not goals

- Production deploys, remote machines, HTTPS, proxies.
- Creating containers. Existing ones can be started, stopped and read.
- Changing whether other applications start at login.

It has failed if a scan breaks a running server, or if it ever stops something the user did not point at.

## Approaches considered

| Part | Picked | Turned down |
|---|---|---|
| Keeping servers alive | systemd user units, one group of processes per server | An own background service: it would redo what systemd does and lose the servers when it crashes |
| Engine | Rust: one `traytya` program (command line, MCP, engine) | |
| Window | A small C++ Qt Widgets program that calls `traytya` and reads its JSON | GTK in Rust and Tauri: neither uses the Qt theme. Kirigami: it draws its own controls, so not every theme reaches them |

## How it works

**The operating system.** All knowledge of Linux is in `src/platform/linux`: systemd, `/proc`, the journal, the XDG folders, application entries and the login entry. The rest uses the functions named in `src/platform/mod.rs`. On Windows the same functions could stand on a job object or service per server, a log file of our own, and a Run key in the registry.

**Files.** One TOML per server in `~/.config/traytya/servers/`. State in `~/.local/state/traytya/`, icons in `~/.cache/traytya/icons/`. All of them can only be read by their owner. A server file that is a link, belongs to someone else or can be changed by others is refused. `~/.config/traytya/settings.toml` holds ports and folders to leave alone, and where projects are.

**Start.** `systemd-run --user` starts `traytya-<id>.service`, which runs `traytya exec <id>`: go to the folder, set the saved settings, run the command. All its child processes land in the same control group. Before starting, the port must be free. The saved settings never appear in a command line or in the unit.

**Stop.** SIGTERM to the whole group, up to 30 seconds to finish, then SIGKILL. systemd does this for the unit of that one server.

**Login.** One autostart entry, `traytya-servers.desktop`, runs `traytya start-login`, which starts every server whose switch is on. The entry is only there while a switch is on. Containers use Docker's own restart policy instead.

**AppImage.** Its program is only there while it runs. Servers and the login entry then use a private copy in `~/.local/share/traytya/bin/`, which is replaced when the program differs.

**State.** Stopped, Starting (running, port not open yet), Running, Stopping, Crashed (with the exit code), or Started elsewhere (something outside the group holds the port).

**Logs.** systemd's journal, plus an optional extra log file (a path that may contain `*`; the newest match is used). Some servers need that because they write their errors to a new temporary folder on every start.

**Icons.** The page's own icon link, `/favicon.svg`, `/favicon.ico`, then a favicon in the project folder, then a tile with the first letter. Only from the server's own address. Applications use their installed icon.

**Scan.** Every listening port, with the process behind it, grouped by program and labelled: Dev server, Container, Background program, Application, Claude, System. Sorted in that order, registered servers first. A request is only sent to dev servers and containers, and only to an address that their own processes answer.

**Checks.** Working (answers, how fast), busy (open connections, processor use, writing), loses data on restart (temporary database or files), can start again (folder, program), interference (another program restarts it, or a registered server has the port).
Verdicts: Safe / Busy, wait / Will lose data / Needs you to check.

**Adopt.** systemd moves the running processes into `traytya-<id>.scope`. No restart. Each process must still be the one the scan saw: same number and same start time. Old output keeps going where it went, and closing the old terminal can still end the server, so the window says so.

**Restart into TrayTya.** Stop, start from the saved command, wait for the port. If it does not answer, stop it, put the exact original command back, start that, and say why.

**MCP.** list, scan, register, adopt, start, stop, restart, logs. A restart that is not Safe is refused and left to the user, unless the same session started the server. Stopping a server that this session did not start needs `user_asked: true`. Removing a server, forcing a restart and the login switch are only in the window and on the command line.

**Window.** Two groups: My servers, Found running. Name with icon, what it is, address, state, at login. Buttons for the selected row, logs below or in a sidebar. Closing hides to the tray; the tray menu starts and stops servers. Quitting leaves servers running.

## Limits

- Logging out or shutting down stops servers.
- The checks cannot see unsaved work inside a server.
