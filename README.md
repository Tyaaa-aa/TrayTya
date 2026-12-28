# TrayTya

TrayTya keeps all the dev and local servers on your computer in one list. You can start and stop them, read their logs, and have them start when you log in. It also finds servers that are already running and can take them over without a restart.

![The TrayTya window, with a list of servers and the log of the chosen one](docs/images/window.png)

<img src="docs/images/panel.png" width="294" alt="The panel that opens from the tray icon, with a switch for each server">

There are two programs. `traytya` does the work and is also the command line and an MCP server for AI assistants. `traytya-window` is a window and tray icon that follow your desktop's Qt theme.

## How it keeps servers running

Every server you start gets its own systemd user unit, so it does not depend on the TrayTya window, a terminal or an assistant's session. You can close all of those and the server goes on. Stopping a server stops everything it started. Its output goes to systemd's journal.

TrayTya has no background service of its own.

## Install

You need Linux with systemd 251 or newer and cgroup v2, which is what current distributions use. Docker is optional.

Packages are on the [releases page](https://github.com/Tyaaa-aa/TrayTya/releases):

| For | File |
|---|---|
| Debian 13, Ubuntu 25.10 and newer | `.deb`, with `sudo apt install ./traytya_*.deb` |
| Fedora, openSUSE Tumbleweed | `.rpm`, with `sudo dnf install ./traytya-*.rpm` or `sudo zypper install --allow-unsigned-rpm ./traytya-*.rpm` |
| Arch and what is based on it | `.pkg.tar.zst`, with `sudo pacman -U traytya-*.pkg.tar.zst` |
| Anything else | `.AppImage`: make it executable and open it. `./TrayTya-*.AppImage list` is the command line |

The AppImage brings its own Qt, so it does not follow your Qt theme.

### From source

You need Rust 1.89 or newer, and for the window CMake, a C++ compiler and Qt 6.4 or newer (Widgets, Network, Svg).

```sh
git clone https://github.com/Tyaaa-aa/TrayTya
cd TrayTya
./install.sh
```

It checks what is missing and names the packages for Arch, Fedora, Debian, Ubuntu and openSUSE. Everything goes to `~/.local`. Set `PREFIX` for another place, for example `PREFIX=$HOME/apps ./install.sh`. Run it again to update; servers that are running are not touched.

`packaging/build.sh deb`, `rpm`, `appimage` or `arch` builds a package from the last commit into `dist/`.

## First steps

See what is already running, and take over what you want to keep:

```sh
traytya scan
traytya adopt port:5173
```

Or register a server yourself and start it:

```sh
traytya add "My site" ~/code/my-site "npm run dev" 5173
traytya start my-site
traytya logs my-site -f
traytya login my-site on
```

The port is where the server listens. TrayTya uses it to see whether the server is up; it does not set the port for you.

## Command line

| Command | What it does |
|---|---|
| `traytya list` | Registered servers and their state |
| `traytya scan` | What else is running, and which projects could be registered |
| `traytya add NAME FOLDER COMMAND [PORT]` | Register a server |
| `traytya start ID` | Start it. `--wait SECONDS` waits until it is up |
| `traytya stop ID` | Stop it and everything it started |
| `traytya restart ID` | Stop and start it. For a server that was taken over, this checks first whether it is safe; `--anyway` skips that |
| `traytya logs ID` | The end of its log. `-n LINES` for more, `-f` to follow |
| `traytya adopt KEY...` | Take over what a scan found. `--all-safe` takes every one whose verdict is not "Needs you to check" |
| `traytya check ID` | Would a restart do harm? |
| `traytya login ID on\|off` | Start it when you log in |
| `traytya remove ID` | Take it off the list. One that TrayTya started has to be stopped first |
| `traytya mcp` | The MCP server for assistants |

An ID is what `list` shows first. The name works too, if only one server has it.

`scan` and `logs` take `--json`. The window uses that and `traytya overview`. The JSON may still change between versions.

## Taking over a running server

Taking over moves the running processes into a unit of their own. Nothing is restarted and the server does not notice. Two things stay as they were until the next restart: its output goes where it went before, so TrayTya has no log of it, and closing the terminal it was started from can still end it.

A restart makes it fully TrayTya's. If the server then does not answer the way it did before, TrayTya puts the original command back and starts that.

Before a restart you see one of these verdicts, with the reasons:

| Verdict | Meaning |
|---|---|
| Safe | It answers, nobody seems to be using it, and it can be started again |
| Busy, wait | It has open connections, uses a lot of processor time or is writing files. An open browser tab counts as a connection |
| Will lose data | Its database or its open files are in a temporary folder |
| Needs you to check | TrayTya can't tell. For example, it answers with an error or not at all, its folder or program is gone, or another program would start it again |

The checks look from the outside. They can't see unsaved work inside a server.

A scan also lists applications, containers, background programs and system services, so you know what holds a port. Not all of those can be taken over, and the scan says why. Containers stay in Docker; TrayTya starts, stops and reads them there. A container without a port is usually a helper, so it is in the folded group at the bottom.

## Safety

- TrayTya only acts on servers that are in your list or that you pick from a scan. It refuses programs of other users, applications, terminals, editors, processes in containers and what a systemd service keeps running.
- Before it moves a process it checks that it is still the one the scan saw, by its number and its start time. Numbers get used again.
- It stops a server through that server's own systemd unit. It never looks for something to stop by name or by port.
- A scan sends one ordinary web request to dev servers and containers, and only to an address that their own processes answer. Everything else is only looked at. For its icon, a server may be asked for its page and picture.
- Settings (environment variables) of a server you take over are saved so it can start again. No command, JSON or MCP answer shows their values, and they never appear in a command line. They are in the server's file as plain text.
- The files under `~/.config/traytya`, `~/.local/state/traytya` and `~/.cache/traytya` can only be read by you. TrayTya refuses a server file that is a link, belongs to someone else or can be changed by other users.
- An assistant connected over MCP can't remove a server, change what starts at login, force a restart that is not safe, or take over what a scan marks as not possible.

An assistant can register and start commands, which then run as you. Connect only assistants that you would let run commands.

## Settings

`~/.config/traytya/settings.toml` is optional:

```toml
# Ports that a scan does not list when their program belongs to another user or the system.
skip_ports = [8080]
# Programs and projects under these folders are never listed.
skip_folders = ["~/work/private"]
# Where to look for projects that could be registered.
projects = ["~/code"]
```

Without `projects`, TrayTya looks in common folder names in your home folder, such as `Projects`, `code`, `src` and `dev`. It finds a project by its `.claude/launch.json`.

Each server is one file in `~/.config/traytya/servers/`.

## AI assistants

`traytya mcp` lets an assistant list, scan, register, take over, start, stop and restart servers, and read their logs. For Claude Code:

```sh
claude mcp add --scope user traytya -- traytya mcp
```

For others that use the common JSON form:

```json
{
  "mcpServers": {
    "traytya": { "command": "traytya", "args": ["mcp"] }
  }
}
```

If the assistant can't find `traytya`, give the full path, such as `/home/you/.local/bin/traytya`.

You can add this to your assistant's instructions:

> Use TrayTya for dev servers and other local servers, not a shell in the background. Call list first. If the server is missing, register it, then start it. Don't stop or restart a server that you did not start unless I ask for it.

## Limits

- Logging out or shutting down stops the servers. Those with the login switch start again when you log in.
- Start at login uses the desktop's autostart folder. Most desktops do that. Some plain window managers don't, and then you can run `traytya start-login` from their own startup file.
- Commands have to listen on a port to be found by a scan.
- Containers have to exist already. Only Docker is supported.
- Linux only for now.

## Tests

```sh
cargo test
cmake -S window -B window/build -DTRAYTYA_TESTS=ON && cmake --build window/build -j && ctest --test-dir window/build
```

The engine's tests start small servers of their own in systemd and stop them again. The window's tests use a stand-in engine.

## Uninstall

```sh
./uninstall.sh
```

This leaves your list of servers in `~/.config/traytya`, and servers that are running go on. The script tells you how to stop those.

## License

[MIT](LICENSE)
