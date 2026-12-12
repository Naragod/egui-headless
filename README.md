# egui-headless

Let an AI agent test your egui app without a screen.

`egui-headless` runs your real [eframe](https://github.com/emilk/egui) app in the background, with no window. It writes down what the screen shows as plain text. An agent reads that text, then clicks, types, scrolls, or drops in files. After each step it gets back what changed.

It works while you use your Mac for other things. It works with the screen locked too.

## Why we built it

To check a change to an app's look, an agent today opens a window and takes a picture.

- The window takes over your screen.
- The picture stops when the screen locks.
- A picture costs an agent hundreds of tokens to read, and it still has to guess where each button sits.

With `egui-headless`, the agent reads text that matches the screen, row by row. Each button carries a short name, a **ref**, so the agent can click it by name. Pictures stay on hand for the times text falls short.

## How it works

1. Your app's `main` checks for `EGUI_HEADLESS=1`. When it is set, the app starts off screen.
2. The app opens a private port on your own machine, guarded by a secret token.
3. `egui-headless-mcp` is an MCP server. MCP is the way agents like Claude Code call tools. It starts your app and speaks to that port.
4. The agent calls tools such as `ui_scene` and `ui_click`. Each call returns text.

Your app runs for real: its own theme, its own clock, its own code. Each frame runs in the same order a window would run it. When the agent goes, the app's `main` returns as it would after a window closes; eframe's `save` and `on_exit` do not run.

## What the agent reads

This is the real scene from the demo app in this repo, at 640 by 480 points, with 3 sample tasks:

```
scene 2 · 640x480 @1x · settled · frame 1.0 ms
limits: extra windows draw inside this one · glow-only apps are unsupported · images still loading show blank · lines, shapes, and plots show only their words · text wraps as on a 1x screen
y8 | label "Tasks" @8-51 | wkrwas4:button "Help" @59-102 | wvrzrsz:button "Open file…" @110-192
y33 | label "New task" @8-61 | wbmdcxp:textinput "New task" @69-309 | wn276f9:checkbox "Urgent"(off) @317-376 | wydsvm7:combobox "List" ="Home" @384-484 | label "List" @492-512 | w5ri568:button "Add"(disabled) @520-559
y57 | label "3 open" @8-48
y86 | w78xji6:checkbox ""(off) @8-28 | label "Buy milk" @36-85 | label "Home" @93-128 | label "urgent" @136-175 | w33gpkw:button "Delete" @183-238
y110 | wse3sq2:checkbox ""(off) @8-28 | label "Call the bank about the card fee" @36-220 | label "Work" @228-259 | w2bq2an:button "Delete" @267-322
y136 | w3s7yip:checkbox ""(off) @8-28 | label "Renew passport" @36-129 | label "Errands" @137-181 | wctku69:button "Delete" @189-244
y170 | label "Tasks by list" @290-358
y177 | label "Drop a file here" @15-105
y265 | text "Home 1" @312-354 | text "Work 1" @401-439 | text "Errands 1" @482-532
y283 | wfk5zqd:button "Details" @8-64
y307 | label "details open 0.00" @8-107
y326 | label "keys seen: 0" @8-77
y463 | label "v0.1 · offline · Sam Torres" @8-153
flags:
! error LOW_CONTRAST "v0.1 · offline · Sam Torres" 1.5:1, floor 4.5
! error UNLABELLED clickable w78xji6 checkbox @8,86 has no name or words
! error UNLABELLED clickable wse3sq2 checkbox @8,110 has no name or words
! error UNLABELLED clickable w3s7yip checkbox @8,136 has no name or words
! warn MISALIGNED "Call the bank about the card fee" sits 2 pt below the middle of its row
```

How to read one line:

| Part | Meaning |
|---|---|
| `y86` | The row starts 86 points from the top |
| `w33gpkw:button "Delete"` | A button with the words "Delete" and the ref `w33gpkw` |
| `@183-238` | It runs from 183 to 238 points from the left |
| `(off)` | Its state: `on` or `off` for a box, `disabled`, `focused`, `hidden` (scrolled out), `covered` (under a window, or under a modal or a pop-up's backdrop that takes its clicks) |
| `="Home"` | The value a field or a picker holds |
| `label "3 open"` | Plain text. It has no ref in the rows, since you cannot click it |

The header says `settled` when nothing on screen is still moving, and no tooltip is still on its way. When a widget holds keyboard focus, the header names it on every read, even when it is scrolled out of view: `focus w33gpkw button "Delete" (hidden, in the list at y86-306)`. `640x480 @1x` is the window in points, and pixels per point. An app that zooms its own text, with `ctx.set_zoom_factor(1.1)`, keeps the window's pixels and gets fewer points, as eframe gives it: a 1280 by 780 window reads `1164x709 @1.1x (zoom 1.1)`, and its picture is still 1280 by 780 pixels. The `limits:` line says what this scene cannot show.

A ref is `w` plus six letters or digits. It comes from what the widget shows, never from its place in a list. Delete a row, and the rows below keep their refs. When several widgets show the same words in the same spot, like a column of `On` switches, each keeps a ref of its own: turn one off, and the others keep theirs.

A widget under an id the app chose, like a picker made with `ComboBox::from_id_salt`, keeps its ref when its words change, as in another language. A ref stays with the widget it first named: scroll, and a widget keeps its ref; it never passes to another widget whose words alone match. A label set to take clicks, with `Label::sense(Sense::click())`, gets a ref like any control.

A row's words help name the controls on it, like each task's `Delete`. Words count when they sit in the control's own row, like the `horizontal` it shares with them, or before the control. So the picks in a side list keep their refs when one turns on and the page beside them changes.

A widget that draws nothing you can see, like a button faded out or drawn wholly transparent until its row is hovered, stays out of the rows. So does a box laid over a row only to take its clicks, when everything drawn inside it belongs to a smaller widget. A note counts them, and `ui_find` lists them marked `unpainted`.

Words show as they are drawn. An icon from an icon font prints as its code, like `"\u{e5c4}"`, so it never reads as empty words. Marks that draw nothing, like a zero-width space, are left out.

## After each action

To delete "Buy milk", the agent calls `ui_click {"ref": "w33gpkw"}`. The reply lists what changed, so the agent skips a second read:

```
scene 3 since 2 · settled
+ wew9y3q label "2 open" @8,57,40,15
+ w5us43e text "Home 0" @312,241,42,14
~ 15 widgets moved by 0,-24
- w4csski label "3 open" @8,57,40,15
- w78xji6 checkbox "" @8,86,20,20 off
- w33gpkw button "Delete" @183,86,55,20
- wi3w7yc label "Buy milk" @36,88,49,15
- wcxn5mz label "Home" @93,88,35,15
- wwtg7a8 label "urgent" @136,88,39,15
- wddu6nt text "Home 1" @312,265,42,14
```

| Mark | Meaning |
|---|---|
| `+` | A new widget |
| `-` | A gone widget |
| `~` | A changed widget, with `(was ...)` at the end |
| `@8,57,40,15` | Its box: left, top, width, height |
| `cursor PointingHand (was Default)` | The pointer's look changed |
| `focus w33gpkw button "Delete" (was none)` | Keyboard focus moved. After a key press this line always shows, even when focus held |
| `seen since last read:` | Text that came and went between reads, like a short toast. It lists 20 at most, then `(+140 more)`, and none when most of the page changed |
| `! new error ...` | A flag this step caused |

Widgets that all slid the same way fold into one line. New words make a new ref, so a count that changes shows as one `-` line and one `+` line.

When an action swaps most of the page, its diff would run longer than the whole scene. Then the reply sums it up instead: the counts, the focus and cursor lines, the first three rows that came or changed, and every new flag. Here the agent cleared a list of 20 tasks:

```
scene 8 since 7 · settled
most of the page changed: 4 new, 89 gone, 5 changed
first new or changed rows:
y57 | label "0 open" @8-48
y195 | text "Home 0" @312-354 | text "Work 0" @401-439 | text "Errands 0" @482-532
y256 | label "keys seen: 3" @8-77
For the rows, read ui_scene; narrow it with root or region, or use ui_find.
```

A diff of 1,000 characters or less, or one shorter than the whole scene, always comes back in full. Past that point a whole read costs less, and its rows read better than `+` and `-` lines. On the demo, it cut four page swaps from about 22,000 characters to about 5,500.

## Problems it finds

Each scene ends with flags. Each flag has a level: `error`, `warn`, or `note`.

| Flag | What it means |
|---|---|
| `CUT` | Words cut off at the edge of their box |
| `ELIDED` | Words shortened with "…" |
| `OVERLAP` | Two pieces of text drawn on top of each other |
| `LOW_CONTRAST` | Text too faint to read against its background |
| `OFFSCREEN` | Part of a widget sits past the window's edge |
| `UNLABELLED` | Something you can click has no name |
| `MISSING_GLYPH` | A letter the font lacks, drawn as a box |
| `MISALIGNED` | Text off the line its neighbors share, or items in one row at different heights |
| `COVERED` | A widget mostly hidden under a window or other paint, or under a box that takes its clicks and draws nothing. Controls under a modal or a pop-up's backdrop that takes their clicks share one flag that counts them |
| `PLACEHOLDER` | Leftover text like "Lorem" or "TODO:" |

Disabled widgets, and words drawn on them, skip the contrast check, the same way the WCAG contrast rules do.

## Rows out of view

A row scrolled out of its list stays out of the scene. The list gets a note instead. Here is the end of the demo's scene with 40 tasks:

```
y463 | label "v0.1 · offline · Sam Torres" @8-153
(31 more rows below the list at y86-306; scroll or use find)
(1 more widgets clipped out of view by their window or panel; use find)
```

`ui_find` still reaches those rows and marks them `hidden`:

```
y456 | wi24i4n:checkbox ""(on,hidden) @8-28 | label "Water plants 3"(hidden) @36-120 | label "Home"(hidden) @128-163 | label "urgent"(hidden) @171-210 | wsw4mnm:button "Delete"(hidden) @218-273
```

A click on a hidden ref is refused, so it never lands on whatever is drawn there:

```
bad_request: wsw4mnm button "Delete" is out of view; scroll or resize first
```

A click on a ref under another widget that egui would hand the click to, like a box laid over the row after it, is refused the same way, and names that widget. Words the reader may select take a click too, so a click on a list aims at the list's own empty room; a list full of words is refused with `names a list ... click a row in it`. A click on a disabled widget's ref is refused as well, since it would do nothing:

```
bad_request: w5ri568 button "Add" is disabled, so a click would do nothing; none was sent. Enable it first, or read the screen for why it is off
```

Some lists lay out only the rows in view, like one drawn with `ScrollArea::show_rows`. The rest are not on the page yet, so no read can list them. The scene and `ui_find` say so:

```
(the list at y19-119 runs on 21886 pt below with nothing laid out; rows there may show only once scrolled into view)
```

## Set it up

`egui-headless` is not on crates.io yet. Add it as a path or git dependency for now.

**1. Change your app's `main`.**

```rust
fn main() -> eframe::Result {
    if egui_headless::wanted() {
        return egui_headless::app("my-app", MyApp::new)
            // Optional: commands an agent can call to set up a test.
            .command("seed", "Add n sample rows", |app: &mut MyApp, args| {
                app.seed(args["n"].as_u64().unwrap_or(5) as usize);
                Ok(serde_json::json!({ "rows": app.rows.len() }))
            })
            .run();
    }
    eframe::run_native("my-app", eframe::NativeOptions::default(), Box::new(|cc| Ok(Box::new(MyApp::new(cc)))))
}
```

If your app sets a smallest or largest window in its `NativeOptions`, hand the same viewport over, so a resize keeps to it: `.viewport(native_options.viewport.clone())`.

**2. Install the MCP server.** From a clone of this repo:

```sh
cargo install --path crates/egui-headless-mcp
```

**3. Add it to your agent.** For Claude Code:

```sh
claude mcp add egui-headless -- egui-headless-mcp
```

For other MCP clients, add this to their server list:

```json
{
  "mcpServers": {
    "egui-headless": { "command": "egui-headless-mcp" }
  }
}
```

**4. Optional: add the skill.** It teaches Claude Code the testing loop:

```sh
mkdir -p ~/.claude/skills && cp -r skills/egui-headless ~/.claude/skills/
```

**5. Ask the agent to test.** For example: "Start my app with `cargo run`, add a task, and check the count."

## The tools

Every tool takes an optional `app`, so one agent can drive several apps at once. Each failure starts with a kind, like `ref_gone:`, so an agent can tell what to do next. [docs/agent-guide.md](docs/agent-guide.md) lists every kind.

| Group | Tool | What it does |
|---|---|---|
| Apps | `app_start` | Start an app off screen: `{"command": "cargo", "args": ["run"], "size": [640, 480]}` |
| | `app_attach` | Connect to an app started some other way, by its ready file |
| | `app_stop` | Stop an app and all it started |
| | `app_list` | Each app's state: `building`, `ready`, `blocked`, `exited`, or `panicked` |
| | `app_log` | The app's stdout, stderr, and its own records |
| | `app_commands`, `app_command` | List and run the app's own commands, like `seed` |
| Read | `ui_scene` | The whole screen as rows. Takes `root`, `region`, `min_severity`, `format` |
| | `ui_find` | Only the rows holding some words, hidden ones too |
| | `ui_screenshot` | A picture, about 1,300 tokens at 1280 by 780, or a PNG saved at `path` |
| Act | `ui_click`, `ui_hover` | Point at a `ref`, or at `x` and `y` |
| | `ui_type_text` | Click a field, then type after its words |
| | `ui_press_key` | A key like `Enter`, with `modifiers`. The reply says where focus is |
| | `ui_scroll`, `ui_drag` | Scroll a list; drag a slider or splitter, and read the screen partway with `frames_at` |
| | `ui_resize` | Change the window size, within the app's smallest and largest |
| | `ui_wait_for` | Wait until some words show, on a `role` or in a `region` if you like |
| | `ui_drop_files`, `ui_set_clipboard` | Drop files in; set what a paste reads |
| | `ui_batch` | Several act steps in one call, with one diff at the end |

Some details:

- `app_start` waits up to `wait_s` seconds (default 60). A first `cargo run` can take longer. Then it returns `building`; call `app_start` again with the same arguments to keep waiting.
- `ui_find {"text": "milk"}` returns the matching rows alone. It is the cheapest read. It ignores case, reads any run of spaces or line breaks as one space, and skips marks that draw nothing.
- `ui_drag {"from": "w3f9ak2", "to": [400, 120], "frames_at": [0.5]}` stops halfway with the button down. The reply holds what changed by that point, then what changed by the end.
- Each action takes `observe`: `diff` (the default), `scene`, or `none`. A diff covers all since the last whole `ui_scene` or diff. A `none` step, a `ui_find`, and a `ui_scene` with `root` or `region` leave that start alone, so read `ui_scene` once first to keep diffs short.
- Each action and read waits for the screen to settle, up to `max_ms` (default 1500). The most you may ask for is 60000.
- `ui_batch` does several steps in one turn: a Tab walk, fill and submit, open then check then close. Each call costs the agent a turn, and each turn reads the whole talk again, so fewer calls save more than shorter replies. Steps before the last read nothing. Each key step before the last says where focus went, so a Tab walk keeps every stop: `step 1 focus wkrwas4 button "Help"`.
- A picture costs about 1,300 tokens at 1280 by 780, more than most diffs and about as much as a whole scene. Take one for color, icons, chart shapes, or a final proof, not to read words the scene already gives. With `path` it saves a PNG and costs no image tokens.
- `ui_type_text` always types after the words already in the field. When its click leaves the field without focus, so the words go nowhere, it says so as `bad_request`, and why: the field is cut off by its list, disabled, or takes no typing.
- `ui_hover` waits out the app's tooltip delay, so the diff shows the tooltip.
- `ui_resize` keeps to the smallest and largest window the app allows, as a window does. The reply says when the window took another size.
- `ui_scene` with `region` returns the widgets whose middle lies in the box. It is a peek: the next diff still runs from your last whole read, and `seen since last read` keeps its words for that read, so a peek prints none. The header still says where focus is.
- When a native file dialog or a long task holds the app for 2 seconds, the reply is `ui_blocked`. It says the request is either `running` or was `dropped`. A running request will finish, so do not send it again. A dropped request never runs, so it is safe to send again.
- An app that follows the system's light or dark mode sees dark. Set `EGUI_HEADLESS_THEME=light` to change that.
- The app keeps its own clipboard. Your Mac's clipboard stays untouched.
- Links the app opens go to the log. Your browser stays shut.

## What the scene leaves out

- Extra windows draw inside the main one.
- `egui-headless` draws with wgpu. Apps that rely on the glow renderer wait for a later release.
- Images still loading show as blank.
- Lines, shapes, and charts drawn with the painter show only their words. The bars in the demo's chart are not in the scene; their labels are.
- Text wraps the way it does on a 1x screen. A Retina screen may wrap it a little differently.
- A wrong number, like a total that does not add up, looks fine to the flags. Check the words yourself, or ask for `ui_screenshot`.

## Try the demo

The demo is a small to-do app in `crates/egui-headless/examples/demo.rs`. It has two commands: `seed` (`{"n": 5}` adds 5 sample tasks; every fourth is done) and `clear`.

```sh
cargo run --example demo        # in a window
```

With the MCP server added, the agent starts it from the repo root with `app_start {"command": "cargo", "args": ["run", "--example", "demo"], "size": [640, 480]}`. Add `"cwd"` when the server runs somewhere else.

The demo has planted faults for an agent to find:

| Fault | How it shows |
|---|---|
| The open count includes done tasks | Tick a task's box. The count stays the same. No flag catches this; you check the number |
| The footer is too faint | `LOW_CONTRAST` on every scene |
| The task boxes have no names | `UNLABELLED` on each task's box |
| A task name over 30 letters sits too low | `MISALIGNED`, like "Call the bank about the card fee" after `seed` |

The repo's own end-to-end test drives the demo through the MCP server:

```sh
EGUI_HEADLESS_DEMO=1 cargo test -p egui-headless-mcp --test e2e -- --ignored demo
```

## Without an MCP client

**Over the server's stdio.** `egui-headless-mcp` speaks JSON-RPC, one JSON object per line. Send `initialize`, then `notifications/initialized`, then one `tools/call` per tool:

```json
{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "me", "version": "0"}}}
{"jsonrpc": "2.0", "method": "notifications/initialized"}
{"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "app_start", "arguments": {"command": "cargo", "args": ["run", "--example", "demo"], "size": [640, 480]}}}
{"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "ui_scene", "arguments": {}}}
```

Each answer is one line with the same `id`. The text is in `result.content[0].text`. A failure sets `result.isError` to `true`.

- Wait for each answer before you send the next call. The server runs calls side by side, so a `ui_scene` sent before `app_start` answers finds no app.
- Keep the server's stdin open until you are done. When it closes, the server stops its apps and quits.

**Straight to the app.** Start the app yourself:

```sh
EGUI_HEADLESS=1 EGUI_HEADLESS_READY=/tmp/demo-ready.json EGUI_HEADLESS_SIZE=640x480 cargo run --example demo
```

Keep the app's stdin open; it quits when stdin closes. Once the port is open, the app writes the ready file:

```json
{"egui_headless":1,"addr":"127.0.0.1:61234","token":"c767fc6fa79e1683c6c33cce30b42fb8","pid":79219,"app":"demo"}
```

Connect to `addr` over TCP. Send one JSON line per request, with the token, an `id`, and an `op`. Each answer is one line with the same `id`:

```
→ {"token": "c767…", "id": 1, "op": "scene"}
← {"id":1,"ok":true,"text":"scene 1 · 640x480 @1x · settled ...","data":{"scene":1,"settled":true}}
→ {"token": "c767…", "id": 2, "op": "click", "target": {"ref": "wkrwas4"}}
→ {"token": "c767…", "id": 3, "op": "click", "target": {"point": [80, 18]}, "observe": "none"}
→ {"token": "c767…", "id": 4, "op": "type_text", "target": {"ref": "wbmdcxp"}, "text": "Pay rent"}
→ {"token": "c767…", "id": 5, "op": "press_key", "key": "Enter"}
→ {"token": "c767…", "id": 6, "op": "command", "name": "seed", "args": {"n": 3}}
```

The ops are `info`, `scene`, `find`, `click`, `hover`, `type_text`, `press_key`, `scroll`, `drag`, `drop_files`, `set_clipboard`, `resize`, `screenshot`, `wait_for`, `command`, and `log`. Each field is in [`protocol.rs`](crates/egui-headless/src/protocol.rs). A failed answer has `"ok": false` and an `error` kind, like `"error": "ref_gone"`.

## Versions

| egui-headless | egui and eframe |
|---|---|
| 0.38.x | 0.38 |

Tested on macOS.

## License

MIT ([LICENSE](LICENSE)). Use, copy, change, and share it for any purpose. Keep the copyright line and the license text with every copy.
