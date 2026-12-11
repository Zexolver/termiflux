# termiflux

A lightweight terminal client for [Fluxer](https://fluxer.app), in pure Rust with
[ratatui](https://ratatui.rs). It runs on Linux, Windows, macOS and Android (Termux).

> **Early alpha.** Direct messages and servers work: reading, live updates, sending.
> Not yet: editing, deleting, reactions, replies from here, unread markers, member lists,
> voice.

## Install

Download the archive for your system from the
[releases](https://github.com/Zexolver/termiflux/releases), unpack it and run `termiflux`.
For example, on 64-bit ARM Linux (this build also runs in Termux):

```
wget https://github.com/Zexolver/termiflux/releases/download/v0.1.0-alpha.3/termiflux-0.1.0-alpha.3-aarch64-unknown-linux-musl.tar.gz
tar xzf termiflux-0.1.0-alpha.3-aarch64-unknown-linux-musl.tar.gz
./termiflux-0.1.0-alpha.3-aarch64-unknown-linux-musl/termiflux
```

On first run termiflux can also make a shorter command, `tif`.

## First run and Settings → Client

The first time it starts, termiflux asks a few questions about itself. The answers can be
changed any time in **Settings → Client** (`s`), or asked again with `termiflux --setup`.

- **Pictures** (images in messages, avatars):
  - *Off*: a message with a picture shows its link, so you still see that something was sent.
  - *ASCII art*: coloured characters, like [ASCILINE](https://github.com/YusufB5/ASCILINE).
    Works in every terminal.
  - *Half-blocks*: two coloured pixels per character cell. Rough, but works in every terminal.
  - *Terminal graphics*: real pictures in terminals that can show them (kitty, sixel, iTerm2).
    termiflux asks the terminal and says whether it can.

  A preview shows what each choice looks like in your terminal.
- **GIFs**: off (link), still (first frame) or animated.
- **`tif` shortcut**: a short command that starts termiflux.

Settings are kept in `config.toml` in your system's config folder (`~/.config/termiflux` on
Linux), or in `$TERMIFLUX_CONFIG_DIR`.

## Signing in

Sign in with your Fluxer email and password; if your account uses an authenticator app,
termiflux asks for its code. Fluxer's bot check (a short proof of work, no pictures to click)
is done for you. The session is kept in `session.json` beside the settings, readable only by
you; `o` on the home screen signs out on this device.

Not yet: signing in with an emailed code (accounts without a password), security keys.

## Using it

The screen has the list of direct messages and servers (in your folders) on the left, the
open conversation in the middle and the box to write in below it.

| Keys | |
|---|---|
| `↑` `↓` or `j` `k` | move in the list, or scroll the messages |
| `Enter` or `→` | open a conversation, a server or a folder |
| `←` | close a server or folder |
| `Tab` / `Shift+Tab` | next / previous pane |
| `i` | write in the open conversation |
| `Enter` (writing) | send; `Alt+Enter` for a new line; `Esc` back to the list |
| `PgUp` `PgDn` | scroll the messages a page |
| `s` | settings |
| `Shift+O` (in the list) | sign out on this device |
| `q` or `Ctrl+C` | quit |

The mouse works too: click in the list, scroll the messages with the wheel.

Messages show Fluxer's formatting (bold, italic, underline, strikethrough, code, quotes,
headings, spoilers), mentions and custom emoji by name. Attachments show their name and
link, and pictures are drawn too if Settings → Client says so.

Try it without an account: `TERMIFLUX_DEMO=1 termiflux` shows made-up servers and messages.

## Plugins (planned)

termiflux will run [extuxer](https://github.com/Zexolver/extuxer) plugins: WebAssembly plugins
meant for every Fluxer client (desktop, mobile, terminal, browser extension), so the same
plugin file works in termiflux and elsewhere. termiflux runs them with
[wasmi](https://github.com/wasmi-labs/wasmi), a pure-Rust interpreter, on every platform it
supports. Plugins are sandboxed: a plugin can only do what the extuxer API offers.

## License

GPL-3.0-or-later.
