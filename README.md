<img src="assets/icon.svg" width="64" height="64" alt="">

# ExoPen

Draw on top of anything on your screen. ExoPen is a free, open-source screen
annotation overlay for Windows, written in Rust: a pen, a highlighter, an
eraser and hand-drawn shapes that float above your desktop, your slides, a
video call or a game replay, and get out of the way when you want to click
through to what is underneath.

![Hand-drawn shapes in the three sloppiness levels, text, an arrow and a highlighter stroke, next to the ExoPen toolbar](docs/demo.png)

## What it does

**Draw over the desktop**

- Pen with speed-based tapering, and real pressure when you use a stylus.
- Highlighter that does not darken where it crosses itself.
- Eraser that removes whole strokes and shapes.
- Rectangle, diamond, ellipse, arrow and line, drawn in a hand-sketched style.
- Text in a handwriting, plain or monospace font, in four sizes. Text always
  sits on top of ink and shapes, whichever was drawn first.
- Laser pointer: a trail that follows the cursor and fades in a moment.
- Fading ink: everything you draw disappears after 2, 5 or 10 seconds.

**Three levels of sloppiness**

Every shape can be drawn as an *Architect* (clean lines), an *Artist* (slightly
wobbly, the default) or a *Cartoonist* (properly messy). Shapes can also have a
hatched, cross-hatched or solid background, a solid, dashed or dotted outline,
sharp or round corners, and any opacity.

**Edit what you drew**

- Select with a click or by dragging a box; Shift adds to the selection.
- Move, resize from the corners, duplicate (Ctrl+D), delete, nudge with the arrow keys.
- Double-click a text to change it.
- Undo and redo everything, including clearing the screen.

**Stay out of the way**

- Cursor mode makes the overlay click-through: the drawing stays visible, the
  mouse works on the windows below and the app you were using gets the
  keyboard back. The toolbar still responds.
- Ghost mode hides the toolbar as well. A hotkey or the tray icon brings it back.
- The overlay stays above other windows, including other always-on-top ones.
- Cursor highlight draws a halo around the mouse pointer for presentations.

**And the rest**

- Whiteboard and blackboard: cover the screen with a clean surface to draw on.
  Going back to cursor mode puts the board away.
- Screenshots of a region or the whole display, with your drawing in them,
  copied to the clipboard and saved to a folder.
- 24 quick colours plus your own, picked from a colour picker.
- Several displays: the overlay lives on one display at a time and remembers
  what you drew on each.
- Every action has a global hotkey that you can change.

## Hotkeys

The combinations below work everywhere, even while another app has the focus.
While you are drawing, the letter alone is enough (`P` for the pen), except
for quitting.

| Action | Hotkey | Action | Hotkey |
| --- | --- | --- | --- |
| Cursor (click through) | `Alt+Shift+C` | Text | `Alt+Shift+T` |
| Select | `Alt+Shift+V` | Undo | `Alt+Shift+Z` |
| Pen | `Alt+Shift+P` | Redo | `Alt+Shift+Y` |
| Highlighter | `Alt+Shift+H` | Clear screen | `Alt+Shift+X` |
| Eraser | `Alt+Shift+E` | Screenshot | `Alt+Shift+S` |
| Laser pointer | `Alt+Shift+K` | Whiteboard | `Alt+Shift+W` |
| Rectangle | `Alt+Shift+R` | Blackboard | `Alt+Shift+B` |
| Diamond | `Alt+Shift+D` | Fading ink | `Alt+Shift+F` |
| Ellipse | `Alt+Shift+O` | Cursor highlight | `Alt+Shift+M` |
| Arrow | `Alt+Shift+A` | Ghost mode | `Alt+Shift+G` |
| Line | `Alt+Shift+L` | Next display | `Alt+Shift+N` |
| Quit | `Alt+Shift+Q` | | |

Also, while drawing: `Esc` backs out one step (finish the text, drop the
selection, close a panel, return to cursor mode), `Ctrl+Z` / `Ctrl+Y` undo and
redo, `Ctrl+A` selects everything, `Delete` removes the selection, hold `Shift`
to draw squares, circles and lines at 15° steps, and the mouse wheel changes
the size of the current tool. Pressing the hotkey of the tool you are already
using returns to cursor mode.

Change any hotkey in **⋯ → Settings**. A hotkey that another app already uses
is shown in red. The other way round, ExoPen's hotkeys are taken system-wide: an
app that uses the same combination for something else will not receive it while
ExoPen runs. Give such an action other keys, or press `Backspace` while
recording to leave it without a hotkey.

## Install

ExoPen needs Windows 10 or 11. There are no prebuilt downloads yet, so build it
from source with a [Rust toolchain](https://rustup.rs) and the Visual Studio
C++ build tools (which include the Windows SDK):

```sh
git clone https://github.com/itsdaymi/exopen
cd exopen
cargo build --release
```

The result is a single file, `target\release\exopen.exe`. Run it and a toolbar
appears at the left edge of the screen; the app also sits in the notification
area. Settings are kept in `%APPDATA%\ExoPen\settings.json`; a file that cannot
be read is copied to `settings.json.bad` before the defaults replace it.

```text
exopen [--display <n>] [--config <file>]
```

### Drawing over games and videos

ExoPen is an ordinary always-on-top window, so it shows over anything that is
itself a window: a game in *borderless* or *windowed* mode, a replay viewer, a
video player. It cannot appear over a game running in *exclusive* fullscreen,
because such a game takes over the whole display. Switch the game to borderless
if the overlay does not show.

## Development

```sh
cargo test                                 # unit tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The app can also be driven by a script for end-to-end checks: it feeds pointer
and keyboard input straight into the UI (the real mouse is never touched) and
saves screenshots of the result.

```sh
cargo run -- --script check.txt
```

```text
action Blackboard            # any action from the hotkey table
action Rectangle
drag 300 200 700 450         # logical pixels on the overlay's display
shot out.png 0 0 900 600     # x y width height; leave them out for the whole display
quit
```

See the top of [`src/script.rs`](src/script.rs) for all commands.

### How it is built

One transparent, undecorated, always-on-top window covers the active display.
The UI is [egui](https://github.com/emilk/egui). Ink is rasterised on the CPU
with [tiny-skia](https://github.com/linebender/tiny-skia) into two layers
(committed ink and whatever is being drawn right now), and only the part that
changed is uploaded to the GPU, so an idle overlay uses no CPU to speak of.

| File | What it holds |
| --- | --- |
| `src/model.rs` | Shapes, styles, hit-testing and the undoable document |
| `src/rough.rs` | The hand-drawn look: wobbly lines, ellipses and hatching |
| `src/freehand.rs` | Pen strokes: smoothing, pressure and tapering |
| `src/render.rs` | Rasterising objects into pixel layers |
| `src/canvas.rs` | Tools and gestures: drawing, selecting, text, fading ink |
| `src/ui.rs`, `src/theme.rs` | Toolbar, panels, settings and their look |
| `src/app.rs` | Window, displays, click-through, hotkeys, screenshots |

## Credits

- The sketchy shapes follow the algorithms of [rough.js](https://roughjs.com),
  and pen strokes those of [perfect-freehand](https://github.com/steveruizok/perfect-freehand);
  both are what [Excalidraw](https://excalidraw.com) uses.
- Handwriting font: [Patrick Hand](https://fonts.google.com/specimen/Patrick+Hand)
  by Patrick Wagesreiter, under the [SIL Open Font License](assets/fonts/PatrickHand-OFL.txt).
- Icons: [Phosphor](https://phosphoricons.com).

## License

[MIT](LICENSE)

Created in [T3 Code](https://t3.codes).
