# elsewhere
Check the time in other places.

<p>
  <img src="docs/map.png" alt="The map view at a held time, with each place's time beside its pin, the night side shaded and a dashed line where the date changes" width="536">
  <img src="docs/list.png" alt="The list view at the same time, with a strip of the day under each place and the time bar below" width="282">
</p>

In the list, each place has a strip of its day, lit while people there are
likely awake: 08:00 to 22:00 by their own clock. The time bar, under both views,
adds the strips up: the taller it stands, the more places are awake, and "5 of 7
awake" counts them at the shown time, which the upright line marks.

## Install

Download the latest build from
[Releases](https://github.com/insomniodev/elsewhere/releases).

**Linux** (x86_64): unpack into `~/.local` to get the app, its launcher entry
and icon:

```sh
tar -xzf elsewhere-*-x86_64-unknown-linux-gnu.tar.gz -C ~/.local --strip-components=1
```

**Windows** (x86_64): unzip anywhere and run `elsewhere.exe`.

**From source** (any platform gpui supports):

```sh
cargo install --locked --git https://github.com/insomniodev/elsewhere
```

macOS builds are not published yet, as they are untested.

## Shortcuts

| Key | Action |
|---|---|
| `↑` `↓` / `Enter` | Move through / pick a search result |
| `Esc` | Clear the search, cancel an edit, leave settings, or return to now |
| `Alt+←` / `Alt+→` | Step the shown time 15 minutes earlier / later |
| `Tab` / `Shift+Tab` | Move to the next / previous control |
| `Enter` / `Space` | Press the focused button |
| `Enter` | Edit the focused place's time |
| `Delete` / `Backspace` | Remove the focused place |
| `Ctrl+↑` / `Ctrl+↓` | Move the focused place up / down the list |
| `Ctrl+Enter` | Hold the time typed in the search and save its place |
| `Ctrl+1` / `Ctrl+2` | Show the list / map |
| `Ctrl+,` | Open settings |
| `Ctrl+W` / `Ctrl+Q` | Close the window / quit |

On macOS, `Cmd` stands in for `Ctrl` in the last four rows.

To see another time, drag or scroll the time bar, or point at it to peek and
click to hold. Or click a saved place's time and type another, or
`Ctrl`+scroll over the map.

The search reads a time too: `5pm`, `17:30 tokyo` or `lisbon 5pm fri`. Every
place shows that moment as you type, and `Enter` holds it.

Blue marks now, and amber a held time, which stays until `Esc` or "back to
now". The copy button in the footer copies the shown time as text, a line for
each place, to paste into a message.

## Architecture

- A [gpui](https://www.gpui.rs) app. `src/app/` holds the UI: the search, the
  list and map views, and the time bar.
- `src/*.rs` holds the gpui-free logic: time readings, waking hours, search,
  sun position, saved cities.
- City, land and time zone data are TSVs in `data/`, embedded in the binary.
  The generators in `src/bin/` build them from the upstream sources
  (`cargo run --features gen --bin <name>`); see `data/manifest.toml`.
- Saved cities live in `~/.config/elsewhere/saved` (`%APPDATA%` on Windows).

## License

[MIT](license.md). Bundled icons and data: [third-party licenses](third_party_licenses.md).
