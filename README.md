# egui-headless

[![CI](https://github.com/naragod/egui-headless/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/naragod/egui-headless/actions/workflows/ci.yml)

`egui-headless` lets an AI agent test your [egui](https://github.com/emilk/egui) app with no window. An agent is a program, like Claude Code, that writes code and checks it for you. Your real app, built on `eframe`, runs out of sight. The agent reads the screen as rows of text. It clicks and types by name, and each step tells it what changed. Your screen stays yours. Tests run while you work, and with the screen locked.

## What the agent reads

This is a real read of the demo app in this repo, with 3 tasks. We cut some rows to fit, at each `...`.

```
scene 2 · 640x480 pt @1x · settled · frame 1.2 ms
...
y57 | label "3 open" @8-48
y86 | w78xji6:checkbox ""(off) @8-28 | label "Buy milk" @36-85 | label "Home" @93-128 | label "urgent" @136-175 | w33gpkw:button "Delete" @183-238
...
flags:
! error LOW_CONTRAST "v0.1 · offline · Sam Torres" 1.5:1, floor 4.5
! error UNLABELLED clickable checkbox with no name or words: 3 in all, w78xji6 y86 @8-28, wse3sq2 y110 @8-28, w3s7yip y136 @8-28
...
```

- `y86` is the top of the row, 86 points down.
- `w33gpkw` is a **ref**, a short name to click by. It stays put when other rows come and go.
- `@183-238` is where the button starts and ends, from the left.
- Each line under `flags:` is a fault in the layout.

To delete "Buy milk", the agent calls `ui_click {"ref": "w33gpkw"}`. The reply lists what changed: `+` is new, `-` is gone, `~` moved or changed.

```
scene 3 since 2 · settled
+ wew9y3q label "2 open" y57 @8-48
...
~ 11 widgets moved by 0,-24
- w4csski label "3 open" y57 @8-48
...
- w33gpkw button "Delete" y86 @183-238
...
```

## Install

```sh
cargo add egui-headless
cargo install egui-headless-mcp --locked
claude mcp add egui-headless -- egui-headless-mcp
```

The first line adds the crate to your app. The second installs the MCP server. MCP is the way agents call tools. The third adds the server to Claude Code. Your app must use egui and `eframe` 0.38. We test the crate on Linux, macOS, and Windows. The MCP server runs on Linux and macOS.

## Wire up your app

Your `main` asks `egui_headless::wanted()`. It says yes when `EGUI_HEADLESS=1` is set. Then the app starts out of sight and waits for the agent. The two talk over a port on your own machine, locked with a secret token.

```rust
fn main() -> eframe::Result {
    if egui_headless::wanted() {
        return egui_headless::app("my-app", MyApp::new)
            // A command the agent can call to load test data.
            .command("seed", "Add n sample rows", |app: &mut MyApp, args| {
                app.seed(args["n"].as_u64().unwrap_or(5) as usize);
                Ok(egui_headless::serde_json::json!({ "rows": app.rows.len() }))
            })
            .run();
    }
    eframe::run_native(
        "my-app",
        eframe::NativeOptions::default(),
        Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
    )
}
```

Does your app set a smallest or largest window? Pass the same viewport with `.viewport(native_options.viewport.clone())`.

Then ask the agent: "Start my app with `cargo run`, add a row, and check the count."

## Tools

| Tool | What it does |
|---|---|
| `app_start`, `app_stop` | Start or stop an app, as in `{"command": "cargo", "args": ["run"]}` |
| `app_attach` | Join an app you started yourself |
| `app_list`, `app_log` | Show each app's state, or its output |
| `app_commands`, `app_command` | List or run the app's own commands, like `seed` |
| `ui_scene` | Read the whole screen as rows, or save it as JSON for a script |
| `ui_find` | Read the rows that hold some words |
| `ui_edges` | List the left and right edges boxes share, and edges a few points off one |
| `ui_screenshot` | Take a picture of the window or a part of it, for color, icons, and charts |
| `ui_click`, `ui_hover` | Point at a control by its name or ref. A hover names the tooltip it shows |
| `ui_hover_many` | Hover many refs or points in one call, each with its tooltip |
| `ui_type_text`, `ui_press_key` | Type words, or press a key |
| `ui_scroll`, `ui_drag` | Scroll a list, and hear how far it moved, or drag a slider |
| `ui_tap`, `ui_hold` | Tap with a finger, or hold one still for a long press |
| `ui_swipe`, `ui_pinch` | Swipe a finger, as down a list, or zoom with two |
| `ui_resize`, `ui_wait_for` | Change the window size, or wait for words to show or go |
| `ui_drop_files`, `ui_set_clipboard` | Drop in files, or set what a paste reads |
| `ui_batch` | Run a few steps in one call |

## Test a phone, a tablet, or Windows

Name the surface when the app starts: `app_start {"command": "cargo", "args": ["run"], "surface": "phone"}`. The app then sees that system and screen, and takes the pointers it has.

| Surface | Screen | Points with | Shortcut key |
|---|---|---|---|
| `phone` | 360 x 780 points at 3x | A finger | Ctrl |
| `tablet` | 753 x 1205 points at 2.125x | A finger | Ctrl |
| `windows` | The app's own window | A mouse and a finger | Ctrl |
| `mac` | The app's own window | A mouse | Cmd |

A click on a phone is refused, and the reply names the finger tool to use. So a test can never pass with a mouse the phone does not have. With no surface, the run is the machine it runs on.

A phone run also has the phone's status bar, its button bar, and a keyboard that comes up when a text field takes focus. The text and the pictures show what they cover, so a Save button lost under the keyboard gets a flag. A tap on it is refused, since the phone would give that tap to the keyboard. This was checked on a Galaxy S22. Sizes for a tablet, or for a phone of another size, are guesses, so there the tap goes through with a note. The [guide](docs/agent-guide.md#bars-and-the-keyboard) shows how an app makes room for them.

This is your app built for your machine, not for the phone. Code marked for one system alone, like `#[cfg(target_os = "android")]`, is left out. Check that part on a real device.

## Flags

Each read ends with flags. A flag names a fault in the layout.

| Flag | What it means |
|---|---|
| `CUT` | Words cut off at the edge of their box |
| `ELIDED` | Words cut short with "…" |
| `OVERLAP` | Two bits of text drawn on top of each other |
| `LOW_CONTRAST` | Text too faint to read |
| `OFFSCREEN` | Part of a widget sits past the edge of the window |
| `UNLABELLED` | Something you can click has no name |
| `SMALL_TARGET` | On a phone or tablet, a control too small for a finger, with another close by |
| `MISSING_GLYPH` | A letter the font lacks, drawn as a box |
| `MISALIGNED` | Text sits off the line its neighbors share |
| `COVERED` | A widget hides under a window or other paint, or a tooltip hides what it is shown for |
| `UNDER_BARS` | A phone's keyboard or bars cover a control |
| `PLACEHOLDER` | Text left over, like "Lorem" or "TODO:" |
| `HOVER_WALL` | A tooltip of 3 or more lines of words with no column of figures, or one whose first line wraps |

The flags check the layout. A wrong number, like a total that adds up wrong, gets past them. The agent checks the words for that.

## Save a test

Save the steps of a walk in a file, and run it with no agent, on your machine or on GitHub:

```json
{
  "app": { "command": "cargo", "args": ["run"] },
  "steps": [
    { "tool": "ui_type_text", "name": "New task", "text": "Feed the cat" },
    { "tool": "ui_click", "name": "Add" },
    { "tool": "ui_wait_for", "text": "Feed the cat", "role": "label" }
  ]
}
```

```sh
egui-headless-mcp test tests/ui
```

It runs the steps on nine screens: Mac, Windows, phone, and tablet, light and dark, small and scaled up. It lists each fault once, with the screens that show it. The [guide](docs/agent-guide.md#saved-tests) shows how to write one.

## Learn more

[`docs/agent-guide.md`](docs/agent-guide.md) holds the rest. It shows how to read a diff, what each error means, and what each read costs. It walks the demo, and drives an app with no MCP client.

## License

MIT, copyright 2026 Mateo ([LICENSE](LICENSE)). Use, copy, change, and share it for any purpose. Keep the copyright line and the license text with every copy.
