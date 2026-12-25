---
name: egui-headless
description: Test an egui or eframe app off screen with the egui-headless MCP tools. Read the screen as text rows with refs, click and type by name or ref, check layout flags. Use when asked to test the UI, check the screen, try a change in the app, find layout faults, or run an egui app headless.
---

# Test an egui app with egui-headless

The `egui-headless` MCP tools run the app with no window. The screen comes back as text. The app must call `egui_headless::wanted()` in its `main`; see the repo's README.

## The loop

1. `app_start {"command": "cargo", "args": ["run"], "size": [640, 480]}`. On `building`, call it again with the same arguments. Testing a phone, tablet, or Windows look? Name it: `"surface": "phone"`.
2. `app_commands`, then `app_command {"name": "seed", "args": {"n": 20}}` to load data, if the app has such a command.
3. `ui_scene` once. Learn the refs: `w33gpkw:button "Delete"`. A ref is `w` plus six letters or digits.
4. Act by name: `ui_click {"name": "Add"}`, `ui_type_text {"name": "New task", "text": "..."}`. When two share a name, act by ref: `{"ref": "w33gpkw"}`. Then `ui_press_key {"key": "Enter"}`. Each returns a diff: `+` new, `-` gone, `~` changed.
5. Check the diff did what the change should do. Check `! new` flag lines.
6. After a click that starts slow work: `ui_wait_for {"text": "Saved", "max_ms": 5000}`. After a delete: `{"text": "Buy milk", "gone": true}`.
7. `ui_find {"text": "..."}` for later reads. It is the cheapest, and it reaches rows scrolled out of view.
8. `app_stop`.

## Spend fewer turns

Each call is a turn, and each turn reads the whole talk again. Fewer calls save more than shorter replies.

- Put steps that go together in one `ui_batch`: a Tab walk, fill and submit, open then check then close. Steps before the last read nothing; one reply comes back. Each key step before the last says where focus went: `step 1 focus wkrwas4 button "Help"`.
- A name saves the `ui_find` for a ref, and reaches what an earlier step of the batch opened. The reply opens with the control it used. It is refused when two fit, with their refs.
- A batch that ends in a few `ui_wait_for` steps is a list of checks. It stops at the first that fails; each line names the row that proves it.
- A batch that fails says `steps 1 to 2 ran; step 4 did not`, then what those steps changed. Do not send them again; go on from the one that failed.
- Read the part you need: `ui_find`, or `ui_scene` with `root` or `region`. A whole scene is about 900 tokens on a small app and 3,900 on a busy page.
- `most of the page changed: 4 new, 89 gone` is a summary: the diff would have run longer than the scene. It keeps focus, the first new rows, and every new flag. Read the part you need next.
- Grade a page of hovers with one `ui_hover_many`, not a `ui_hover` each.
- A picture costs about 1,300 tokens at 1280x780; `{"region": [x, y, w, h]}` takes the part you need, about 80 tokens for a 300x200 card. Take one for color, icons, chart shapes, or a last proof. Never take one to read words the scene gives. `{"path": "shots/card.png"}` saves it with no image tokens, making the folder.

## Phones, tablets, and Windows

- `surface` is `phone`, `tablet`, `windows`, or `mac`; none means this machine. It sets the screen, the shortcut key, and what may point.
- A phone or tablet takes `ui_tap`, `ui_hold`, `ui_swipe`, and `ui_pinch`. The mouse tools are refused there, and the reply names the one to use. `windows` takes both kinds.
- No hover on a phone: read a tooltip with `ui_hold`. It holds 1000 ms, a long press; `"ms": 300` with a `path` pictures the pressed color.
- `ui_swipe {"from": "...", "dy": -300}` goes down a list and coasts. `"rest": true` stops it with the finger. The first swipe of a run scrolls no list; swipe again.
- Swipe from a chart and from beside it. A chart that takes drags can trap the page.
- A phone's bars and keyboard cover the app. The header says `bars 27/48, app told · keyboard from y438`; a covered row reads `(under keyboard)`, and `UNDER_BARS` names the controls lost there. Tap each field, then check the button you press next still shows. A tap on a covered part of a `phone` run is refused, as the phone would keep it: a fault in the page. A `tablet` run, or a phone at another size than its own, sends it with a note.
- `ui_press_key {"key": "BrowserBack"}` closes the keyboard, as the phone's Back does. With the keyboard down, the app gets the key.
- `app not told`: the app does not know where the bars are, as stock egui 0.38 on Android. If its phone build does tell egui, add `.knows_safe_area()` to the headless app and lay out in `ctx.content_rect()`.
- Test each page on each surface the app ships for. A pass on `mac` says nothing about a phone.

## Save the walk as a test

Once a walk passes, save it as JSON, and run it on every screen with `egui-headless-mcp test FILE_OR_FOLDER`:

```json
{ "app": {"command": "cargo", "args": ["run"], "env": {"MY_APP_DATA": "{scratch}"}},
  "steps": [{"tool": "ui_type_text", "name": "New task", "text": "Milk"}, {"tool": "ui_click", "name": "Add"},
            {"tool": "ui_wait_for", "text": "Milk", "role": "label"}] }
```

- No `screens` means nine: Mac, Windows, phone, and tablet. Steps are `ui_batch` steps with whole names, no refs. A click is a tap on a phone, and a control out of view is scrolled to first.
- `"only": ["mac"]` on a step a phone cannot do, like a hover. `"allow": ["LOW_CONTRAST v0.1"]` lets a known fault pass.
- `{scratch}` is an empty folder for each screen. Keep the app's files there, never real data.
- It fails on a step that fails, and on any `error` flag. Fix the page before you reach for `allow`.

## Rules of thumb

- A wrong number looks fine to the flags. Work out what a count or total should be and compare.
- A diff covers all since your last read: a diff, a `ui_scene` whole or in part, `ui_find`, `ui_wait_for`, or `ui_edges`. `observe: "none"` leaves that start alone.
- `ui_hover` ends with `tooltip: "lead" · y33 @59-252 · 193 pt wide · 1 line · 4 pt below wkrwas4 button "Help"`, or `tooltip: none`. `HOVER_WALL` flags a tooltip of 3+ lines of words with no column of figures, or a lead that wraps.
- Many hovers: one `ui_hover_many {"targets": ["wkrwas4", [330, 320]]}`. One line each: `1 wkrwas4: "lead" · ... · 1 line · ...`, or `no tooltip`, with its new flags under it.
- Rows under an open tooltip read `(covered)` but raise no flag. `COVERED` on a tooltip means it hides what it is shown for, like a card over the bar it explains: a real fault.
- Charts: painted words read as `text "Rent" @966-994` rows, and filled bars and slices as `shape 40x100 "" @920-960` (width x height, then edges). Aim a hover at a shape by `x` and `y`; a slice's box is not the slice.
- Long words cut at 100 characters with `[...]`; `"full": true` on `ui_scene` or `ui_find` prints them whole.
- Flags with one cause share a line: `9 in all, w78xji6 y86 @8-28, ..., and 6 more`. `"full": true` lists each.
- `ui_edges` lists the left and right edges boxes share and calls out a near miss: an edge a few points off a column.
- `(faded)` words were faded by a hover on purpose; they skip the contrast check.
- `(hidden)` rows are scrolled out. Scroll first: `ui_scroll {"ref": "...", "dy": -300}`. A click on a hidden, covered, or disabled ref is refused.
- A scroll or swipe says what it moved, with `observe: "none"` too: `the list at y86-306 @8-632 moved 300 pt down, 956 pt to go`. `no list moved` means it changed no list: aim inside one of those it names. `to its end` means stop.
- A long page in one read: `ui_resize` to a height of 3000, `ui_scene`, resize back.
- A script that checks the screen: `ui_scene {"path": "/tmp/s.json"}` saves all of it as JSON, hidden rows too. The guide lists the fields.
- After `ui_press_key`, the `focus` line names the widget the next key reaches.
- `no changes: the click was sent to ...` means the act landed and nothing came of it. A color or a chart line can still change with no row to show it: picture the region.
- A ref from an earlier run works once the app restarts, with a `note:` on what it names now. One of several alike is refused until you read the screen.
- `gone` counts rows scrolled out of view, and words left in a field. Read its `note:` lines: a list not laid out in full, or words this run never saw.
- New words make a new ref. After a change, take refs from the diff, not from memory.
- A batch: `{"steps": [{"tool": "ui_type_text", "name": "New task", "text": "Milk"}, {"tool": "ui_press_key", "key": "Enter"}]}`. `app` and `observe` go on the batch, not a step.

## Errors

Each failure starts with its kind.

| Kind | Do |
|---|---|
| `ref_gone` | Read the scene again, or use a ref the words list |
| `bad_request` | Read the words: use the tool they name, scroll, resize, close a window, or use a ref from a scene |
| `bad_args` | Fix the argument the words name |
| `ui_blocked` | `running`: wait, then read; do not send again. `dropped`: send again after a read answers |
| `timeout` | The words never showed, or never went, in `max_ms` (at most 60000). The reply names the closest row |
| `exited`, `panicked` | Read the stderr tail; `app_log` has more |
| `no_app`, `building` | `app_start`, or call it again |
| `no_reply` | Do not send it again; `ui_scene` shows what it did |
| `spawn_failed` | Fix `command`, `args`, or `cwd` |
| `name_taken` | Give the new app an `app` name, or `app_stop` the old one |

The full guide: `docs/agent-guide.md` in the egui-headless repo.
