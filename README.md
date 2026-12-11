# termiflux

A lightweight terminal client for [Fluxer](https://fluxer.app), in pure Rust with
[ratatui](https://ratatui.rs). It runs on Linux, Windows, macOS and Android (Termux).

> **Early alpha.** This build has the first-run setup and the client settings; signing in,
> servers, channels and messages come next.

## Install

Download the archive for your system from the
[releases](https://github.com/Zexolver/termiflux/releases), unpack it and run `termiflux`.
For example, on 64-bit ARM Linux (this build also runs in Termux):

```
wget https://github.com/Zexolver/termiflux/releases/download/v0.1.0-alpha.1/termiflux-0.1.0-alpha.1-aarch64-unknown-linux-musl.tar.gz
tar xzf termiflux-0.1.0-alpha.1-aarch64-unknown-linux-musl.tar.gz
./termiflux-0.1.0-alpha.1-aarch64-unknown-linux-musl/termiflux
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

## Plugins (planned)

Plugins will be WebAssembly modules run by [wasmi](https://github.com/wasmi-labs/wasmi), a
pure-Rust interpreter, so the same plugin file works on every platform termiflux runs on,
desktop and mobile. They are sandboxed: a plugin can only do what the plugin API offers.
The API, a plugin SDK and example plugins live in
[termiflux-plugins](https://github.com/Zexolver/termiflux-plugins).

## License

GPL-3.0-or-later.
