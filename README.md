# termiflux

A lightweight terminal client for [Fluxer](https://fluxer.app), in pure Rust with
[ratatui](https://ratatui.rs). It runs on Linux, Windows, macOS and Android (Termux).

> **Alpha.** Direct messages and servers work: reading, live updates, sending, replying,
> editing, deleting, unread and ping markers, pinned DMs, nicknames, members and profiles,
> Fluxer settings and extuxer plugins. Not yet: reactions, older messages, threads, voice.

## Install

Download the archive for your system from the
[releases](https://github.com/Zexolver/termiflux/releases), unpack it and run `termiflux`.
For example, on 64-bit ARM Linux (this build also runs in Termux):

```
wget https://github.com/Zexolver/termiflux/releases/download/v0.1.0-alpha.6/termiflux-0.1.0-alpha.6-aarch64-unknown-linux-musl.tar.gz
tar xzf termiflux-0.1.0-alpha.6-aarch64-unknown-linux-musl.tar.gz
./termiflux-0.1.0-alpha.6-aarch64-unknown-linux-musl/termiflux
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

The screen is laid out like Fluxer's own:

- the **server rail** on the far left: direct messages (`DM`), then your servers as coloured
  tiles with their initials and your folders as 📁 tiles in their colour (Enter opens a
  folder). A white pill marks unread servers, a red number your pings;
- the **channel column**: a server's channels by category, or your direct messages with the
  pinned ones first, people's status dots and your nicknames for friends; unread channels
  are bold, pings counted in red. At its foot, your name and status, and **⚙ Settings**;
- the **conversation**, with its header (and its topic), and the box to write in;
- the **side panel** on the right (F3, `m`, or the header's button): a server's members by
  role and status, or, in a DM, the person's profile (status, pronouns, bio).

| Keys | |
|---|---|
| `Tab` / `Shift+Tab` | next / previous pane |
| `↑` `↓` or `j` `k` | move |
| `Enter` or `→` | open |
| `←` or `Esc` | back |
| `i` | write a message |
| `F2`, `Ctrl+S` or `s` | settings |
| `F3`, `Ctrl+B` or `m` | the side panel |
| `?` or `F1` | all the keys |
| `q` or `Ctrl+C` | quit |
| **In a conversation** | |
| `↑` `↓` | pick a message |
| `r` or `Enter` | reply to it |
| `e` / `d` | edit / delete it (yours) |
| `PgUp` `PgDn`, `End` | scroll, back to the newest |
| **Writing** | |
| `Enter` / `Alt+Enter` | send / new line |
| `↑` in an empty box | edit your last message |
| `Esc` | stop replying or editing, then leave the box |
| `Shift+O` (rail or channels) | sign out on this device |

The mouse works too: click tiles, channels, messages, ⚙ Settings and the side panel's
button; scroll with the wheel.

Messages show Fluxer's formatting (bold, italic, underline, strikethrough, code, quotes,
headings, spoilers), mentions and custom emoji by name; messages that ping you are
highlighted. Attachments show their name and link, and pictures are drawn too if Settings →
Client says so. Opening a conversation marks it read.

Try it without an account: `TERMIFLUX_DEMO=1 termiflux` shows made-up servers and messages.

## Settings

F2, Ctrl+S, `s` or the ⚙ button. Three sections:

- **Client**: how termiflux itself works (the first-run questions: pictures, GIFs, the `tif`
  shortcut).
- **Fluxer**: your account, sent to Fluxer (status, custom status, display name, pronouns,
  about me), and how conversations look here (24-hour clock, who's typing, a bell on pings).
- **Extuxer**: plugins.

## Plugins

termiflux runs [extuxer](https://github.com/Zexolver/extuxer) plugins: WebAssembly plugins
meant for every Fluxer client, so the same plugin file works in termiflux and elsewhere. In
Settings → Extuxer:

- **Get plugins** lists the ones in [extuxer-plugins](https://github.com/Zexolver/extuxer-plugins)
  (like Platform Indicators: 📱 or 🖥 next to people's names) and installs one with Enter;
- **Add a plugin** takes a `.wasm` file's path or link;
- Enter turns a plugin on or off (asking first if it wants permissions), → shows its own
  settings, `x` removes it.

Plugins are kept in the `plugins` folder beside the settings. They run sandboxed in
[wasmi](https://github.com/wasmi-labs/wasmi), with a limit on how long each call may run, so
a broken plugin is stopped rather than freezing termiflux.

## License

GPL-3.0-or-later.
