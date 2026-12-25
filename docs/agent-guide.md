# Testing an egui app with egui-headless: a guide for agents

This guide is for an AI agent that tests a change to an egui or eframe app. It assumes the `egui-headless` MCP tools are set up. See the [README](../README.md) for setup.

## The loop

1. **Start.** `app_start {"command": "cargo", "args": ["run"], "size": [640, 480]}`. Give a size, so the layout is the same each run. If it returns `building`, call it again with the same arguments. To test a phone, tablet, or Windows look, [name the surface](#phones-tablets-and-windows).
2. **Set up.** `app_commands` lists what the app offers, like `seed`. Use them to load data quickly instead of clicking it in.
3. **Read.** `ui_scene` once, to learn the refs. After that, `ui_find {"text": "..."}` reads just the rows you care about.
4. **Act.** `ui_click`, `ui_type_text`, `ui_press_key`, and the rest, [by name](#acts-by-name) or by ref. Each one returns a diff: what changed since your last read. Put steps that go together in one `ui_batch`.
5. **Check the diff.** Did the thing you expected show up? Did anything else change?
6. **Check the flags.** A line that starts with `! new` is a fault this step caused.
7. **Wait when the app is slow.** After a click that starts work, `ui_wait_for {"text": "Saved", "max_ms": 5000}`. Add `"role": "label"` or a `"region"` when the same words may show elsewhere, like in a side bar. After a delete, `"gone": true` [waits for words to go](#waits).
8. **Take a picture when the text cannot answer.** A wrong color, a chart's bars, an icon, or a last proof. `ui_screenshot`, with a `region` for the part you need. Never take one to read words; the scene gives them.
9. **Stop.** `app_stop`.

## A worked example on the demo

The demo is a to-do app in this repo. Start it from the repo root:

```
app_start {"command": "cargo", "args": ["run", "--example", "demo"], "size": [640, 480]}
```

```
ready: demo (pid 71418) at 127.0.0.1:62410
demo · protocol 1
command seed: Add n sample tasks (default 5); every fourth is done
command clear: Remove every task
command sheet: Open the note page; its button hides under a phone's keyboard unless safe is true

Next: ui_scene to read the screen.
```

Find the form:

```
ui_find {"text": "New task"}
```

```
scene 1 · 640x480 pt @1x · settled · frame 0.6 ms
y33 | label "New task" @8-61 | wbmdcxp:textinput "New task" @69-309 | wn276f9:checkbox "Urgent"(off) @317-376 | wnxm2mv:combobox "List" ="Home" @384-484 | label "List" @492-512 | w5ri568:button "Add"(disabled) @520-559
```

Add two tasks in one call. `ui_batch` runs the steps in order and returns one reply for all of them:

```
ui_batch {"steps": [
  {"tool": "ui_type_text", "ref": "wbmdcxp", "text": "Buy milk"}, {"tool": "ui_press_key", "key": "Enter"},
  {"tool": "ui_type_text", "ref": "wbmdcxp", "text": "Pay rent"}, {"tool": "ui_press_key", "key": "Enter"}]}
```

```
step 2 focus none
scene 5 since 1 · settled
+ wew9y3q label "2 open" y57 @8-48
+ w78xji6 checkbox "" y86 @8-28 off
+ w33gpkw button "Delete" y86 @136-190
+ wi3w7yc label "Buy milk" y88 @36-85
+ wcxn5mz label "Home" y88 @93-128
...
~ 6 widgets moved by 0,44
- wivx7xt label "0 open" y57 @8-48
...
cursor Text (was Default)
focus none
seen since last read: "Added: Buy milk", "Added: Pay rent", "Home 1", "keys seen: 2"
flags:
! new error UNLABELLED clickable checkbox with no name or words: 2 in all, w78xji6 y86 @8-28, w6hjbgw y110 @8-28
```

`step 2 focus none` says where focus went after the first Enter. The diff says `since 1`: it runs from your last read, here the `ui_find`. The count says `2 open`. `seen since last read` lists words that showed and went between the two reads, like the `Added:` toasts.

Find the new row:

```
ui_find {"text": "Buy milk"}
```

```
scene 6 · 640x480 pt @1x · settled · cursor Text · frame 1.4 ms
y86 | w78xji6:checkbox ""(off) @8-28 | label "Buy milk" @36-85 | label "Home" @93-128 | w33gpkw:button "Delete" @136-190
```

Then tick "Buy milk" as done:

```
ui_click {"ref": "w78xji6"}
```

```
scene 7 since 5 · settled
~ w78xji6 checkbox "" y86 @8-28 on  (was "" off)
cursor Default (was Text)
```

The box turned on, and no other widget changed. The count still says `2 open`, but only one task is open. **That is a bug.** No flag catches it; a wrong number looks fine to the flags. You catch it by knowing what the count should be.

Now read the flags:

```
ui_scene {"min_severity": "warn"}
```

```
...
y57 | label "2 open" @8-48
y86 | w78xji6:checkbox ""(on) @8-28 | label "Buy milk" @36-85 | label "Home" @93-128 | w33gpkw:button "Delete" @136-190
y110 | w6hjbgw:checkbox ""(off) @8-28 | label "Pay rent" @36-84 | label "Home" @92-127 | wnfy5f5:button "Delete" @135-190
...
flags:
! error LOW_CONTRAST "v0.1 · offline · Sam Torres" 1.5:1, floor 4.5
! error UNLABELLED clickable checkbox with no name or words: 2 in all, w78xji6 y86 @8-28, w6hjbgw y110 @8-28
```

Two more faults: the footer is too faint, and the task boxes have no names. A long task name adds a third: `! warn MISALIGNED "Call the bank about the card fee" sits 2 pt below the middle of its row`.

## How to read a scene

```
scene 2 · 640x480 pt @1x · settled · frame 1.0 ms
limits: extra windows draw inside this one · ...
y86 | w78xji6:checkbox ""(off) @8-28 | label "Buy milk" @36-85 | label "Home" @93-128 | w33gpkw:button "Delete" @183-238
```

| Part | Meaning |
|---|---|
| `scene 2` | The read's number. Diffs name it: `scene 3 since 2` |
| `phone` | After the number: the surface `app_start` named, if it did |
| `640x480 pt @1x` | Window size in points, and pixels per point. Past 1x the pixels show too: `640x480 pt (1280x960 px) @2x`, the size of a picture. An app that zooms shows `(zoom 1.1)`: its points are the window's over the zoom, and its pictures keep the window's pixels: `1164x709 pt (1280x780 px) @1.1x (zoom 1.1)` |
| `bars 27/48, app told` | On a phone or tablet: how much of the top and bottom the system's bars take, and whether the app is told. See [Bars and the keyboard](#bars-and-the-keyboard) |
| `keyboard from y438` | The keyboard is up, and covers the screen from there down |
| `settled` | Nothing is moving and no tooltip is on its way. `moving` means a spinner or fade was still going after `max_ms` |
| `focus w33gpkw button "Delete" (hidden, in the list at y86-306)` | The widget that holds keyboard focus, on every read, even out of view |
| `limits:` | What this scene cannot show |
| `y86` | The row's top, in points from the window's top |
| `w33gpkw:button "Delete"` | Ref, role, and words. Only things you can act on show a ref |
| `@183-238` | Left and right edges, in points |
| `(off)`, `(on,hidden)` | States: `on`, `off`, `open`, `closed`, `disabled`, `focused`, `elided`, `hidden`, `partly hidden`, `covered` (under a window, or a modal or a pop-up's backdrop that takes its clicks), `under keyboard`, `under status bar`, `under button bar`, `faded` (see below), and in `ui_find` `unpainted` |
| `="Home"` | The value a field or picker holds |
| `["Add a task" @55-115, "Enter" @227-259]` | A control that draws its words in two or more runs, like a row that is one button, lists each run with its edges, so a gap or an empty column shows |
| `text "Rent" @966-994` | Words drawn with the painter, like a chart's callouts and axis words. A chart taller than a row that draws two or more runs of words lists each as a row of its own, even when its name holds them |
| `shape 67x70 "" @300-367` | A filled shape no control owns, like a chart's bar or slice: its width and height, then its edges. Aim a hover at it by `x` and `y` |
| `tooltip y33 @59-252 · 193 pt wide · 1 line · 4 pt below wkrwas4 button "Help"` | A tooltip: the rows under it are its own. See [Hovers and tooltips](#hovers-and-tooltips) |
| `(31 more rows below the list at y86-306; scroll or use find)` | Rows scrolled out of view |

A ref is `w` plus six letters or digits. It is made from the widget's role and words, so it stays the same when other rows come and go. It changes when the words change: `"2 open"` and `"3 open"` have different refs. Widgets that show the same words in the same spot, like a column of `On` switches, each keep their own ref: turn one off, and only its ref changes. A field with only grey hint words is named by them, whether they show or not.

A widget under an id the app chose, like a picker made with `ComboBox::from_id_salt`, keeps its ref when its words change, as in another language. A ref stays with the widget it first named, through scrolls and clicks; it never passes to another widget whose words alone match. Icons from an icon font print as their code, like `"\u{e5c4}"`.

A control's ref takes in its row's words when they sit in its own row, like the `horizontal` it shares with them, or before it. Words after it in another part of the page, like the page beside a side list, never do, so a pick keeps its ref when it turns on.

A ref mostly comes out the same when the app restarts, so one from an earlier run still works. Its first use says what it names now: `note: this run had not shown wbmdcxp yet; here it is textinput "New task" y33 @69-309`. Check those words. Widgets that read alike, with no row words or app id to tell them apart, get their refs by order, and in a new run the order may differ. An old ref to one of those is refused until a reply in this run shows it.

A widget that draws nothing you can see, like a button faded out or drawn wholly transparent until its row is hovered, is left out of the rows, with a note that counts them. `ui_find` lists it as `unpainted`. Hover its row, and the diff shows it come. A box laid over a row only to take its clicks draws nothing too. When it lies over a control, `COVERED` says so, and a click on that control's ref is refused, since the box would take it.

A label set to take clicks, with `Label::sense(Sense::click())`, gets a ref like any control. Marks that draw nothing, like a zero-width space, are left out of the words.

A row scrolled out of its list stays out of the scene; the list gets a note instead, and `ui_find` still reaches the row, marked `hidden`:

```
(31 more rows below the list at y86-306; scroll or use find)
y456 | wi24i4n:checkbox ""(on,hidden) @8-28 | label "Water plants 3"(hidden) @36-120 | label "Home"(hidden) @128-163 | label "urgent"(hidden) @171-210 | wsw4mnm:button "Delete"(hidden) @218-273
```

A list that lays out only the rows in view, like one drawn with `ScrollArea::show_rows`, says so: `(the list at y19-119 runs on 21886 pt below with nothing laid out; rows there may show only once scrolled into view)`. `ui_find` cannot reach those rows; scroll, then find again.

To read a long page in one go, make the window tall, read, and put it back: `ui_resize {"width": 640, "height": 3000}`, then `ui_scene`, then `ui_resize` to the old size. Lists that lay out only the rows in view fill the tall window too. A list with a height of its own stays cut, and the scene still says how many rows are below it. The tall window does not show how the page looks at its true size, whether a scroll reaches the end, or what a phone's bars cover. Check those at the true size.

`ui_scene` can narrow what it returns:

| Argument | Example | Returns |
|---|---|---|
| `min_severity` | `"warn"` | Only flags at this level or worse; the rows stay |
| `region` | `[0, 0, 480, 80]` | Only widgets whose middle lies in that box: left, top, width, height |
| `root` | `"wvfqkrj"` | Only that widget and what it holds, like one window |
| `format` | `"table"` | One tab-separated line per widget, with the full box |
| `full` | `true` | Words whole. Past 100 characters they are cut with `[...]` otherwise. `ui_find` takes it too. Each flag gets a line of its own |

Words drawn see-through while the pointer rests on the window, in a colour other words show at least twice as solid, read `faded`: a chart hover that fades the other bars to pick one out. They skip the contrast check, since they step back on purpose. Words on a disabled control never read faded.

## Acts by name

`ui_click`, `ui_tap`, `ui_hold`, `ui_hover`, and `ui_type_text` take a `name` in place of a ref or a point. The app finds the control on the current screen, so there is no `ui_find` first, and a batch can act on what an earlier step opened:

```
ui_batch {"steps": [
  {"tool": "ui_type_text", "name": "New task", "text": "Eggs"},
  {"tool": "ui_click", "name": "Add"},
  {"tool": "ui_wait_for", "text": "Eggs", "role": "textinput", "gone": true},
  {"tool": "ui_wait_for", "text": "5 open"}]}
```

```
step 1: name "New task" is wbmdcxp textinput "New task" y33 @69-309
step 2: name "Add" is w5ri568 button "Add" y33 @520-559
step 3 gone: "Eggs"
step 4 found "5 open": w7hnzqp label "5 open" y57 @8-48
scene 8 since 2 · settled
...
```

- A name is the words a row prints in quotes. Case and runs of space are ignored. A value, like the `="Home"` of a picker, is no name.
- The reply opens with the control it used, and its ref.
- A control with this very name comes first. If there is none, the app waits for the screen to settle. Then a control whose name holds the words will do. Words and numbers stay whole: `Delete 1` is not `Delete 10`, and `No` is not `Notes`.
- `ui_type_text` looks at fields alone, the others at controls alone. A plain label is neither.
- Two or more fit: none is used, and the reply lists them. Give one's ref, or add a `"role"`:

```
bad_request: 4 controls fit the name "Delete", so none was used: w33gpkw button "Delete" y86 @136-190 · w3z3d9b button "Delete" y110 @183-238 · w2bq2an button "Delete" y135 @267-322 · wctku69 button "Delete" y160 @189-244. Give the ref of one
```

- Controls scrolled out of view count too, marked `(hidden)`. When the one that fits is out of view, disabled, or covered, the act is refused as it is by ref.
- None fits: `no control is named "Remove"`, then the closest ones. A field with a plain label beside it has no name of its own; the reply gives its ref. A list with rows not laid out gets a note, as the control may be on one of those.
- A button that shows its shortcut has it in its name, like `button "Add a task Enter"`. `"Add a task"` still finds it, as long as no other name holds those words.
- `ui_scroll`, `ui_swipe`, `ui_pinch`, `ui_drag`, and `ui_hover_many` take refs and points alone.

## Waits

`ui_wait_for {"text": "Saved"}` waits until a shown widget holds the words, even on a screen that still moves. It never cuts a number: `2 open` does not match `12 open`. Parts of words do match.

With `"gone": true` it waits until no widget holds them:

- A row scrolled out of view is still there. So are words left in a field; `"role": "label"` leaves the field out.
- It looks each time the screen settles, so the click before it has done its work. Work that lands later can still bring the words back. Wait first for something that work shows, then for what should be gone.
- `note: the list at y86-306 runs on 900 pt below with nothing laid out; scroll it to be sure`: the words may be on a row the app has not laid out.
- `note: w7hnzqp label "12 open" y57 @8-53 has "2 open" inside a longer number, which does not count`: look at that row, as it may be the one you mean.
- `note: nothing this run remembers held "Buy mlk"; check the spelling`: words that never showed are always gone.
- It takes no `region`, as a row can scroll out of one.

A `timeout` names what came closest, or what still holds the words. A batch of waits is a list of checks: it stops at the first that fails, and each line gives its proof.

## How to read a diff

```
scene 3 since 2 · settled
+ wew9y3q label "2 open" y57 @8-48
~ 15 widgets moved by 0,-24
- w4csski label "3 open" y57 @8-48
- w33gpkw button "Delete" y86 @183-238
~ wbmdcxp textinput "New task" ="Pay rent" y33 @69-309 focused  (was "New task")
seen since last read: "Added: Pay rent"
flags:
! new error UNLABELLED clickable w6hjbgw checkbox y136 @8-28 has no name or words
```

| Line | Meaning |
|---|---|
| `scene 3 since 2` | Changes from read 2 to read 3 |
| `+` | A widget that showed up |
| `-` | A widget that went away |
| `~ ... (was ...)` | A widget that changed. `(was ...)` holds the old words, value, and states |
| `~ 15 widgets moved by 0,-24` | Many widgets slid the same way, folded into one line |
| `y57 @8-48` | The top, then the left and right edges, as a scene row prints them |
| `(was 60x20)` | A widget that only changed size: its old width and height |
| `cursor PointingHand (was Default)` | The pointer's look changed |
| `focus wbmdcxp textinput "New task" (was none)` | Keyboard focus moved; `focus none` when it left every widget. After `ui_press_key` the line always shows, even when focus held; with `observe: "none"` it ends the status line |
| `copied "Milk"`, `link "https://..."` | The app copied text or opened a link since the last whole read |
| `seen since last read:` | Words that showed and went between two reads, like a toast. At most 20, then `(+140 more)`; none when most of the page changed |
| `! new` | A flag this step caused |

A diff covers everything since your last read: a diff, a `ui_scene` whole or in part, `ui_find`, `ui_wait_for`, or `ui_edges`. The diff's first line names it: `since 2`. A part of the screen you did not read, like rows outside a `region`, may have changed before that read; the next diff leaves those changes out. A step with `observe: "none"` reads nothing, so it leaves the start in place, and the next diff shows its change too. The `seen since last read` words wait for the next whole `ui_scene` or diff: a part of the scene prints none of them, so its header stays short; it still names focus.

### When an act changes nothing

The reply says so, and where the act went:

```
no changes: the click was sent at 600,470, and no control took it; it changed no row or state
```

- A ref is named with its words: `the tap was sent to wkrwas4 button "Help"`.
- A click or tap at a point names the control that took it, or says none did. Text sent to a point with no field says `no field has focus`.
- When earlier steps changed something and this one did not, their rows come first, then `the click was sent to ...; it changed no row or state`.
- `no changes since your last read, though the screen changed in between` means the act did something and it went back, like a toggle pressed twice.
- `no changes on screen, but the app sent a window or clipboard command` means the work left the window. Read `app_log`.
- The reply covers what the screen did until it settled. Work that lands later, like a slow load, is not in it: use `ui_wait_for`.
- Rows hold words, states, and places. A new color or a moved chart line changes no row. Take a `ui_screenshot` of the region to see those.

### What a scroll moved

A `ui_scroll` or a `ui_swipe` says which lists moved, how far, and how far each can still go. With `observe: "none"` the status holds it. Else it is the last line.

```
ok · scene 8 · settled · the list at y86-306 @8-632 moved 300 pt down, 956 pt to go
the list at y86-306 @8-632 moved 956 pt down, to its end
no list moved; here: the list at y86-306 @8-632, room for 0 pt up and 1256 down
```

- `y86-306 @8-632` is where the list shows, and where to aim. `no list moved` means the turn landed beside every list, on a list at its end, or on a chart that keeps the wheel. A list that is disabled or under a modal is not named; one the app lets scroll by its bar alone is, though no turn moves it.
- A list inside a list may take part of a turn. Both are named, with a `;` between them. One that the turn also pushed off the screen is `a list now out of view`.
- `to its end, though its last 120 pt lie past the window` is a fault in the page: the list is taller than its window, and no scroll shows those rows.
- The figure is the app's own. A list that loads more rows as it goes can grow past it.
- In a `ui_batch`, each scroll before the last step gets a line: `step 1: the list at ...`.

### When most of the page changed

A diff that would run past 1,000 characters and past the whole scene comes back as a summary. Opening another page, clearing a list, or a long scroll does that. A whole read costs less there, and its rows read better than `+` and `-` lines.

```
scene 8 since 7 · settled
most of the page changed: 4 new, 89 gone, 5 changed
first new or changed rows:
y57 | label "0 open" @8-48
y195 | text "Home 0" @312-354 | text "Work 0" @401-439 | text "Errands 0" @482-532
y256 | label "keys seen: 3" @8-77
For the rows, read ui_scene; narrow it with root or region, or use ui_find.
```

The summary keeps the counts, the cursor, focus, and seen lines, the first three rows that came or changed, and every `! new` flag. The next diff runs from this read. For the rest, read the part you need with `ui_find` or `region`, or the whole `ui_scene`.

A diff of 1,000 characters or less, or one shorter than the whole scene, always comes back in full. On the demo, the summary cut four page swaps from about 22,000 characters to about 5,500.

### When a step of a batch fails

A `ui_batch` stops there. The reply starts with the error. Then it says which steps ran, and what they changed:

```
ref_gone: step 3 of 4: wdkeset was button "Delete" and now names nothing. Refs with the same words: wa3fjmx. Read the scene again.
steps 1 to 2 ran; step 4 did not
step 2 focus none
scene 7 since 4 · settled
+ wm6eseu label "1 open" y57 @8-48
...
```

Do not send the steps that ran again. Go on from the one that failed. `Next: ui_scene` on the second line means no changes were read, so read them. A batch with a wrong argument runs no step, and says so.

## Flags

| Flag | What it means | What to do |
|---|---|---|
| `CUT` | Words cut off at the edge of their box | Widen the box or let it wrap |
| `ELIDED` | Words shortened with "…" | Check the full words still reach the user, like in a hover |
| `OVERLAP` | Two pieces of text drawn on top of each other | Fix the layout |
| `LOW_CONTRAST` | Text too faint against its background | Darken the text or lighten the background |
| `OFFSCREEN` | Part of a widget past the window's edge | Try a larger `ui_resize`; if the app should fit, fix the layout |
| `UNLABELLED` | A clickable thing with no name. As a `note`: its words are painted on, so you can read them here and a screen reader cannot | Give it words or a label. For the note, name it with `response.widget_info(..)` |
| `SMALL_TARGET` | On a `phone` or `tablet` run: a control too small to hit with a finger, with another close by. `warn`: a side under 24 dp, and the two are too close. `note`: a side under 48 dp, the size Android asks for. One dp is one point, times the app's zoom | Make it larger, or give it room |
| `MISSING_GLYPH` | A letter the font lacks | Add a font that has it |
| `MISALIGNED` | Text off the line its neighbors share, or items in one row at different heights | Fix the alignment or the row's layout |
| `COVERED` | A widget mostly hidden under a window or other paint, or under a box that takes its clicks and draws nothing. Controls under a modal or a pop-up's backdrop share one flag: `7 controls lie under a modal; ...`. Words drawn under later paint of their own layer, like a label under a bar: `text "Rent" y60 @966-994 40% hidden under later paint`. A tooltip, only over what it is shown for: `tooltip "Rent" covers 60% of shape 40x80 y100 @20-60, what it is shown for` | Expected while a window or modal is open; a fault if not. A tooltip over what it explains is always a fault |
| `UNDER_BARS` | On a phone or tablet, a control that lies under the keyboard, the status bar, or the button bar, or words under the status bar. A row that a scroll brings clear is no fault, so it is left out | Lay the page out in `Context::content_rect()`, or put it in a scroll area |
| `PLACEHOLDER` | Leftover text like "Lorem" or "TODO:" | Replace it |
| `HOVER_WALL` | A tooltip of 3 or more lines of words with no column of figures, or one whose first line wraps | Cut it to a short lead, or set its figures in a column |

Each flag is `error`, `warn`, or `note`. Notes are often fine.

Flags with one cause share a line: `UNLABELLED clickable checkbox with no name or words: 9 in all, w78xji6 y86 @8-28, w6hjbgw y110 @8-28, wr8b2y4 y134 @8-28, and 6 more`. `ui_scene {"full": true}` lists each one, and so does the [saved scene](#a-scene-for-a-script).

An icon, like a cross or a mark of an icon font, has a contrast floor of 3, where small text has 4.5.

Disabled widgets, and words drawn on them, skip the contrast check, the same way the WCAG contrast rules do. So do words a hover fades, marked `faded`.

## Hovers and tooltips

`ui_hover` waits out the app's tooltip delay, so a tooltip shows in its diff. Its reply always ends with a `tooltip:` line: the tooltip's first words, where it sits, its width, its lines, and what it is shown for. Or `tooltip: none`. A second hover over the same widget says `no changes`, then names the same tooltip, so you can tell "same tooltip" from "no tooltip".

```
ui_hover {"ref": "wfk5zqd"}
```

```
scene 7 since 6 · settled
+ wedifrh label "Shows more about each task, like when you added it, which list it sits on, and whether it is urgent.[...]" y288 @15-509
- wcgenpp label "Opens a short guide to the app" y40 @66-245
flags:
! new warn HOVER_WALL tooltip lead "Shows more about each task, like when you added it, which list it sits on, and whether it is urgent.[...]" wraps to 2 lines
tooltip: "Shows more about each task, like when you added it, which list it sits on, and whether it is urgent.[...]" · y281 @8-516 · 508 pt wide · 2 lines · 4 pt below wfk5zqd button "Details"
```

What a tooltip is shown for reads one of three ways: a widget by its ref, `its widget at y163 @290-550` for a part the scene does not list, like a chart, or `the pointer at 151,18` for a card the app draws on its own. `ui_find {"text": "Shows more", "full": true}` reads the words whole.

In a scene, a tooltip's rows come last, under a line that says where it sits:

```
tooltip y257 @290-392 · 102 pt wide · 3 lines · 4 pt below its widget at y163 @290-550
y264 | label "Home" @297-332
y286 | label "Open" @297-329 | label "2" @345-352
y310 | label "Done" @297-328 | label "0" @345-352
```

Lines count words side by side as one. The figures `2` and `0` line up in a column, so this tooltip is no wall though it runs 3 lines.

A tooltip or card the app shows may lie over the widget you hover next. `ui_hover` on that widget's ref points at its middle anyway, since moving the pointer is what closes the card. A click on it is still refused while the card covers it.

A tooltip you hovered for lies over the page by design. The rows under it read `(covered)`, since a click there lands on the card, but no `COVERED` flag names them. The flag fires only when the tooltip hides what it is shown for: its widget, or for a chart or a card at the pointer, the part under the pointer, like a bar. A card over the figure it explains reads `! warn COVERED tooltip "Rent" covers 60% of shape 40x80 y100 @20-60, what it is shown for`.

### Many hovers in one call

`ui_hover_many` hovers each ref or point in turn, waits out the tooltip at each, and answers once: a line for each, with its tooltip's lead, place, width, and lines, or `no tooltip`, and under it each flag new since your last read. A page of 30 hovers costs one call.

```
ui_hover_many {"targets": ["wkrwas4", "wfk5zqd", [330, 320], [600, 20]]}
```

```
scene 3 · 4 hovers
1 wkrwas4: "Opens a short guide to the app" · y33 @59-252 · 193 pt wide · 1 line · 4 pt below wkrwas4 button "Help"
2 wfk5zqd: "Shows more about each task, like when you added it, which list it sits on, and whether it is urgent.[...]" · y381 @8-516 · 508 pt wide · 2 lines · 4 pt below wfk5zqd button "Details"
  ! warn HOVER_WALL tooltip lead "Shows more about each task, like when you added it, which list it sits on, and whether it is urgent.[...]" wraps to 2 lines
3 330,320: "Home" · y357 @290-392 · 102 pt wide · 3 lines · 4 pt below its widget at y263 @290-550
4 600,20: no tooltip
```

A target it cannot reach, like a gone ref, gets its refusal on its line, and the rest go on. `max_ms` is the wait at each one. It takes 1 to 60 targets. The next diff runs from the last hover, and the tooltips the reply named stay out of the next `seen since last read`.

## Phones, tablets, and Windows

Give `app_start` the surface you test: `phone`, `tablet`, `windows`, or `mac`. With none, the run is the machine it runs on.

```
app_start {"command": "cargo", "args": ["run", "--example", "demo"], "surface": "phone"}
```

```
ready: demo (pid 24358) at 127.0.0.1:59594 · phone: act with ui_tap, ui_hold, ui_swipe, ui_pinch
```

| Surface | Mouse tools | Finger tools | Shortcut key | Size, unless you give one |
|---|---|---|---|---|
| `phone` | Refused | Work | Ctrl | 360 x 780 points at 3x, a Galaxy S22 or S24 |
| `tablet` | Refused | Work | Ctrl | 753 x 1205 points at 2.125x, a Galaxy Tab S11 |
| `windows` | Work | Work | Ctrl | The app's own |
| `mac` | Work | Refused | Cmd | The app's own |

- The mouse tools are `ui_click`, `ui_hover`, `ui_hover_many`, `ui_scroll`, and `ui_drag`. The finger tools are the four below. Every other tool works on every surface.
- A refusal names the way out: `bad_request: ui_click is a mouse; this run is a phone. Use ui_tap.`
- A phone or tablet app fills the screen, so the app's smallest and largest window do not count. `ui_resize {"width": 780, "height": 360}` turns the phone on its side.
- The app is still built for your machine. Code under `#[cfg(target_os = "android")]` or `cfg!(windows)` acts as your machine's.
- Your machine draws it too. A `windows` run on a Mac shows the Windows keys and layout, not Windows' own graphics or title bar. For those, run the app on Windows. This repo's `.github/workflows/ci.yml` shows how to do it on GitHub.

| Tool | What the finger does |
|---|---|
| `ui_tap {"ref": "w3f9ak2"}` | Down, about 80 ms, up. Refused where a click is |
| `ui_hold {"ref": "w3f9ak2"}` | Down, still for `ms` (default 1000, at most 10000), up. Reads a tooltip, opens a long-press menu |
| `ui_swipe {"from": "w3f9ak2", "dy": -300}` | Down, a straight move over about 200 ms, up. Give `dx` and `dy`, or `to`. Negative `dy` goes down a list, as on `ui_scroll` |
| `ui_pinch {"ref": "w3f9ak2", "scale": 2}` | Two fingers on the target. Above 1 spreads, below 1 closes; 0.1 to 10 |

After a lift nothing points at the screen, so nothing stays hovered. `ui_type_text` taps its field on a phone or tablet. On `windows` it uses what pointed last.

A hold replies in two parts:

```
while held 1000 ms at 80,45:
scene 2 since 1 · settled
+ wcgenpp label "Opens a short guide to the app" y66 @66-245
after the lift:
scene 3 since 2 · settled
- wcgenpp label "Opens a short guide to the app" y66 @66-245
```

- egui takes a press past 0.8 s for a long press, unless the app sets another time. A shorter hold is a slow tap and still clicks. A lift within 50 ms of that time gets a note, since it may do neither.
- To see a pressed color, hold for less than a long press and take the picture then: `{"ref": "w3f9ak2", "ms": 300, "path": "shots/held.png"}`. egui drops the pressed look once the long press fires.
- A button with both a tooltip and a long-press menu shows the menu alone.

A swipe lifts while it moves, so a list coasts on for up to 4 s. The reply waits for it, 5000 ms at most unless you set `max_ms`.

- `"rest": true` holds the finger still before the lift. The list then moves as far as the finger did. Use it for a slider or a sheet, and with `frames_at`, which reads the screen at each stop.
- The first swipe of a run scrolls no list. egui lets a finger scroll once it has seen a touch, on a phone too. The reply says so; swipe again.
- Swipe from more than one place. A chart that takes drags keeps the page still when a swipe starts on it, and `ui_scroll` would pass over that fault.
- A swipe past the edge is refused with the farthest it may go. So is one too short to be more than a tap.

In a `ui_batch`, a step before the last keeps what its hold, swipe, or drag showed, as `step 2: while held 1000 ms at ...`.

### Bars and the keyboard

A phone keeps a strip at the top for its status bar and one at the bottom for its three buttons. When a text field takes focus, a keyboard slides over the lower part of the app. A `phone` or `tablet` run has all three, in the text and in pictures. Tap a field, and the reply says what the keyboard did:

```
ui_tap {"ref": "w5g68ij"}
```

```
scene 3 since 2 · settled
~ w5g68ij textinput "Note" y60 @45-325 focused  (was "Note")
keyboard up from y438, over 1 row
focus w5g68ij textinput "Note" (was none)
```

The next scene shows what it hides:

```
scene 4 · phone · 360x780 pt (1080x2340 px) @3x · bars 27/48, app told · keyboard from y438 · settled · focus w5g68ij textinput "Note" · frame 0.8 ms
...
y696 | whc8sxv:button "Save note"(under keyboard) @8-128
flags:
! note UNDER_BARS keyboard covers 1 control: whc8sxv button "Save note". Press BrowserBack to close it, or scroll
```

A tap there goes to the keyboard on a phone, so on a `phone` run it is refused, and the app gets nothing:

```
ui_tap {"ref": "whc8sxv"}
```

```
bad_request: whc8sxv button "Save note" lies under the keyboard (y438-780). The phone gives this touch to the keyboard, so none was sent. Press BrowserBack to close it, or scroll.
```

- The same goes for `ui_hold`, `ui_pinch`, and the start of a `ui_swipe`, under the keyboard, the status bar, or the button bar. A person has the same trouble, so read a refusal as a fault in the page, not in the test.
- A widget with a free part takes the tap there.
- A swipe that starts on the page and ends over a bar or the keyboard stays with the app.
- `ui_type_text` closes the keyboard by itself when it lies over the field, and says so: `closed the keyboard, which lay over the field`.
- Where a size is a guess, as on a `tablet` run or a phone at another size than its own, the touch goes to the app with a note: `lies under the button bar (y1157-1205), a guessed size; the device may keep a touch there`.

`ui_press_key {"key": "BrowserBack"}` is the phone's Back button. While the keyboard is up it closes the keyboard, and the app gets no key:

```
closed the keyboard; the app got no key
scene 5 since 4 · settled
keyboard down
focus w5g68ij textinput "Note"
```

Tap the field to bring the keyboard back. It also drops when focus leaves the last field.

**Make room for them in the app.** egui 0.38 on Android does not tell an app where the bars are, so the header says `app not told` and the page may start under the status bar, as it would on the phone. If your phone build does tell egui, by filling `RawInput::safe_area_insets`, say so where the app starts:

```rust
egui_headless::app("my-app", build).knows_safe_area().run()
```

The run then fills the insets on every frame, and the header says `app told`. Lay the page out in `ui.ctx().content_rect()`, the part of the screen that is left. `egui_headless::keyboard_up(ctx)` says whether the keyboard is up, for a page that changes with it. Off a phone run it says no.

What to know before you trust it:

- The sizes, and which touches the phone keeps, were read on a Galaxy S22 with Android 16: 27 points on top, 48 below, and a keyboard of 342. On its side, the keyboard takes 198. A size nobody read says `guessed`, like `bars guessed 24/48` on a tablet. Another phone or keyboard app has its own.
- The bottom bar is the one with three buttons. Phones set to swipe for Back have a thinner one.
- On its side, the phone's header reads `bars top 30, right 48`. The app is also told of 27 points on the left, where the camera sits.
- An app's own `raw_input_hook` runs last, so insets it sets win.
- The keyboard stays up while its field keeps focus, even scrolled out of view, where a phone may drop it. An app that hides the keyboard with `ViewportCommand::IMEAllowed` is not followed.
- `"env": {"EGUI_HEADLESS_BARS": "none"}` on `app_start` runs with no bars and no keyboard. The header says `bars none`.

## Edges

`ui_edges` lists the left and right edges that two or more boxes share, and calls out an edge a few points off a column, the kind of fault the eye finds and the numbers hide. Boxes are the widgets that show and the boxes drawn with an outline, like a card or a group frame. A window, a pop-up, and a tooltip each line up on their own, never with the page under them. It takes `region` and `root`, as `ui_scene` does.

```
ui_edges {"region": [0, 80, 640, 60]}
```

```
scene 11 · 640x480 pt @1x · settled · frame 0.8 ms
left x8: 2 boxes, y86-130, first w78xji6 checkbox "" y86
left x36: 2 boxes, y88-128, first label "Buy milk" y88
...
right x190: 2 boxes, y86-130, first w33gpkw button "Delete" y86
```

The demo has no near miss. On a page whose switch sits off the column under it, one reads:

```
! near miss: wa1b2c3 checkbox "On" y40 left edge x946 is 7 pt right of the left x939 that 5 boxes share, y60-200
```

Edges within 1 pt share a line. A near miss is an edge that 1 or 2 boxes share, 2 to 12 pt off a line that 3 or more share, on its side. A box set in from an outlined box whose edge is the column's sits in the frame's margin, and is no miss; nor is the frame round a column.

## A scene for a script

`ui_scene {"path": "/tmp/s.json"}` saves the whole screen as JSON and answers in one line. The app makes the folder.

```
saved /tmp/s.json · scene 3 · settled · 275 widgets, 1 list, 15 flags
```

```json
{"format": 1, "scene": 3, "settled": true, "size": [640.0, 480.0], "scale": 1.0, "zoom": 1.0,
 "widgets": [{"ref": "w33gpkw", "role": "button", "name": "Delete", "drawn": null, "value": "",
              "parts": [], "rect": [182.91, 86.0, 54.84, 20.0], "shown": [182.91, 86.0, 54.84, 20.0],
              "states": [], "in": "", "list": 0, "clickable": true, "tooltip": false}],
 "lists": [{"rect": [8.0, 86.0, 464.06, 220.0], "content": [8.0, 86.0, 464.06, 1476.0],
            "vertical": true, "horizontal": false, "past": [0.0, 0.0], "to_go": [0.0, 1256.0], "in": ""}],
 "flags": [{"severity": "warn", "kind": "OFFSCREEN", "detail": "w7yyr6d \"keys seen: 0\" 11 pt past the bottom edge", "refs": ["w7yyr6d"]}],
 "covers": []}
```

- A box is `[x, y, width, height]` in points, as `region` takes it. A pair is across, then down.
- Every widget is there. One scrolled out has the state `hidden`, and `shown` is null.
- `name` and `value` are whole, as the app wrote them. `drawn` holds the words on screen when an ellipsis cuts them short. `states` are the words a `table` prints. `parts` are the runs of words one control draws, each with its left and right edges.
- `list` counts into `lists`, from 0. A list's `rect` is the part of its rows in view, so it can be narrower than the box a scroll names. `past` is what lies before the part in view, and `to_go` what lies after: 0 at the end. Both are null for a list whose place egui does not tell.
- `refs` name the widgets a flag is about.
- `covers` holds a phone's bars and keyboard, by `kind` and `rect`.
- `format` counts up when a field changes its meaning. New fields may come at any time.
- `path` goes with no `root`, `region`, `format`, `full`, or `min_severity`. Filter the file.
- The refs in the file work in the next call. The next diff still runs from your last read.

## Saved tests

A saved test is a file of steps that runs with no agent. Once you have walked a feature by hand, save the walk. It then runs on every screen the app ships for, on your machine or on GitHub:

```sh
egui-headless-mcp test tests/ui            # a file, or a folder of .json files
```

```json
{
  "app": { "command": "cargo", "args": ["run", "--example", "demo"] },
  "screens": ["mac", "windows-125", "phone"],
  "steps": [
    { "tool": "ui_type_text", "name": "New task", "text": "Feed the cat" },
    { "tool": "ui_click", "name": "Add" },
    { "tool": "ui_wait_for", "text": "Feed the cat", "role": "label" }
  ],
  "allow": ["LOW_CONTRAST v0.1"]
}
```

```
tests/ui/add.json
  FAIL  mac: 2 reads showed an error below
  FAIL  windows-125: 2 reads showed an error below
  FAIL  phone: step 2 ui_click "Add": bad_request: w5ri568 button "Add" is out of view; scroll or resize first
  error UNLABELLED clickable wsdtc4n checkbox y86 @8-28 has no name or words · mac, windows-125
  error CUT "Urgent" shows 25 of 41 pt wide ("Urge") · phone
  ...
1 test, 3 screens: 3 failed, 7 faults
```

The Mac and Windows screens fail on the box with no name. The phone fails since its Add button lies past the right edge, where no finger can get to it. Each fault is one line, with the screens that showed it.

It exits with 0 when every screen passed, 1 when one failed, and 2 when a file is wrong. A wrong step or screen in any file stops the run before an app starts.

**Screens.** Leave `screens` out to run all nine:

| Name | What it is |
|---|---|
| `mac`, `mac-light`, `mac-small` | Dark mode, light mode, and an 800 x 600 window |
| `windows`, `windows-125`, `windows-150` | A scale of 100%, 125%, and 150% |
| `phone`, `phone-sideways` | Upright, and 780 x 360 |
| `tablet` | Upright |

Or describe your own: `{"name": "wide", "surface": "windows", "size": [1920, 1080], "scale": 1.5, "theme": "light"}`. Each screen gets a fresh start of the app, one after the other.

**Steps** are the steps `ui_batch` takes, and two more: `app_command`, and `reveal {"name": "..."}`, which brings a control into view and leaves it there.

- Give names. A ref is refused, since it can change from run to run.
- The control is brought into view first. The test turns each list the control sits in, and looks down a list that lays out only the rows in view. Here the name must be the whole name, not a part of it.
- `ui_click` is a tap on a phone or tablet, and a right click there is a hold. On a Mac, a tap is a click.
- `"only": ["mac", "windows"]` runs a step on those screens alone. It takes a screen's name or a surface: `mac` means every Mac screen, `mac-light` that one alone. A step that no screen here runs gets a note. An act the screen has no pointer for, like a hover on a phone, has to have it. So does a point, like `x` and `y`, which differs from screen to screen.

**What fails a screen.** A step that fails ends it. The test also reads the screen before the first step and after each one, and an `error` flag in any read fails the screen. A `warn` is printed and fails nothing; a `note` is left out. While the screen still moves, an `error` that may pass with the move, like a faint word half way through a fade, counts as a `warn` and says so. A page whose spinner never stops stays that way, so read those lines. A panic on any of the app's threads fails the screen too, though no row shows it.

`allow` lets a fault pass: its kind, then whole words from its line, like `"LOW_CONTRAST v0.1"`. A line that let nothing pass is named, so you can take it out.

Two more warnings are about the test itself. One names an act that changed nothing. The other names a wait for words that showed before the act ahead of it. That wait proves nothing about the act: "Feed the cat" is in the text field once you type it, so the wait above asks for a `label`.

**Data.** Each screen gets an empty folder of its own. `{scratch}` in `args` or `env` becomes its path: `"env": {"MY_APP_DATA": "{scratch}"}`. An app that saves to disk should keep its files there, or one run changes the next. Never point a test at real data.

Paths in the file, like `cwd` or a file to drop, start at the file's own folder. A `command` given as a path, like `bin/todo`, starts at `cwd` when there is one. With no `cwd` the app runs where you ran the test. The app may take 10 minutes to build. A shell with an `EGUI_HEADLESS_` setting of its own is refused, since each app would take it up.

## Pictures

`ui_screenshot` takes `region`, `[x, y, width, height]` in points, for the part you need, and `scale`, at most 4, like `0.5` for half the width and height. A picture costs about its pixels over 750 in tokens: the whole 1280x780 window about 1,300, a 300x200 card about 80. `path` saves it, and makes the folders it names, with no image tokens.

## Errors

Every failed call starts with a kind, then words. The words say what happened and what to do.

| Kind | Means | What to do |
|---|---|---|
| `bad_args` | A tool argument is wrong or misspelt: `ui_click takes no rf; it takes app, button, ...`. In a batch, no step ran | Fix the argument |
| `bad_request` | The app refused the request. The surface has no such pointer, like a mouse on a phone. Or the ref was never shown, or is out of view, or is covered by a window or a phone's bars or keyboard, or lies under a widget that would take the click. Or a click named a disabled widget, which would do nothing. Or it named a list whose rows take the click everywhere: click a row in it. Or the point lies outside the window. Or no control, or more than one, has the `name`. Or `ui_type_text` clicked a field that took no focus, so nothing was typed | Read the words. Use the tool they name. Scroll, resize, close the window, or enable the control first. Use a ref from a scene |
| `ref_gone` | The ref named something that changed or left. The words list refs with the same words | Read the scene again, or use a listed ref |
| `ui_blocked` | The app's own code held its UI thread for 2 s, like a file dialog or a long task | `running`: it will finish; do not send it again. `dropped`: it never ran; send it again after a read answers |
| `timeout` | `ui_wait_for` saw no such words in `max_ms`, or with `gone` still saw them | Check the words, give a longer `max_ms`, or read the scene |
| `unknown_command` | No app command by that name. The words list the ones there are | Use a listed name |
| `command_failed` | The app's command returned an error, like `n must be at most 10000; got 20000` | Fix its `args` |
| `no_app` | No app is running, or none by that name | `app_start` first, or check `app` |
| `building` | The app has not written its ready file yet | Call `app_start` again with the same arguments |
| `exited` | The app quit. The words hold the end of its stderr | Read the stderr; fix the command or the build |
| `panicked` | The app panicked. The words hold the panic | Read the panic; `app_log` has more |
| `refused` | The app's ready file is from another version, the app is too old to take a `surface`, or an attach names an app this server started | Rebuild the app and the server from the same version; an app the server started needs no attach |
| `bad_ready` | The file given to `app_attach` is no ready file | Give the path the app wrote its ready file to |
| `spawn_failed` | The command could not start | Fix `command`, `args`, or `cwd` |
| `name_taken` | An app that other arguments started runs by this name, and the call gave no `app` | Give the new one an `app` name, or `app_stop` the old one |
| `no_reply` | The app gave no answer in time. The request may still run | Do not send it again; `ui_scene` shows what it did |
| `bad_token` | Wrong token on the wire | Read the token from the ready file again |
| `io` | The connection broke, or a picture could not be saved, or a ready file could not be read | `app_list` to see the state; start the app again. When the words say a hold ran, do not send it again |

Two refusals, word for word:

```
bad_request: wsw4mnm button "Delete" is out of view; scroll or resize first
bad_request: w5ri568 button "Add" is disabled, so a click would do nothing; none was sent. Enable it first, or read the screen for why it is off
```

Each action and read waits for the screen to settle, up to `max_ms` (default 1500; 5000 for a swipe). A wait may last at most 60000 ms. Past that, `max_ms` is refused as `bad_args`.

## What the scene cannot see

- **Wrong numbers.** A total that does not add up looks fine. Work out what it should be and compare.
- **How paint looks.** A filled shape, like a bar or a slice, shows only its box: a ring's slice is not its box. Lines and curves show nothing. Use `ui_screenshot` with a `region` to see them.
- **Colors and icons.** The scene names text and controls, not how they look, other than the contrast flag.
- **Extra windows.** They draw inside the main window.
- **Loading images.** They show as blank.
- **Retina wrapping.** On a 1x run, text wraps as on a 1x screen. `phone` and `tablet` runs use their own scale.
- **glow apps.** `egui-headless` draws with wgpu. Apps that rely on the glow renderer wait for a later release.

When the scene cannot answer, take a picture. `ui_screenshot` returns the image. `ui_screenshot {"path": "shot.png"}` saves it instead and costs no image tokens.

## Cost

Each call is a turn, and each turn reads the whole talk again. So the cheapest walk takes fewer calls, then reads less in each.

| Read | Size, measured |
|---|---|
| `ui_find` | A few rows: about 50 to 100 tokens |
| An action's diff | About 10 to 200 tokens; a summed up page swap about 100 to 400 |
| `ui_scene` | The whole screen: about 900 tokens for the demo with 20 tasks; about 3,900 for a busy page with a long table |
| `ui_edges` | About 100 to 350 tokens for the demo |
| `ui_hover_many` | About 40 tokens a hover, more for a flag; about 1,200 for 30 hovers |
| `ui_screenshot` | About 1,300 tokens at 1280 by 780 pixels, whatever it shows; about 80 for a 300 by 200 `region` |

The demo numbers are characters over 4, an estimate.

Tips:

- Put steps that go together in one `ui_batch`: type then Enter, a Tab walk, fill and submit, open then check then close. Steps before the last read nothing, and the batch returns one reply. A batch may end in `ui_wait_for`; the reply says `step 3 found "Saved": wivx7xt label "Saved" y57 @8-48`, then what every step changed. Each key step before the last says where focus went: `step 1 focus wkrwas4 button "Help"`.
- Grade many hovers with one `ui_hover_many`, not a `ui_hover` each.
- Use `observe: "none"` on a step whose result you do not need, like a scroll, whose status still says what moved. Then read with `ui_find`.
- Read the part you need: `ui_find`, or `ui_scene` with `root` or `region`, before a whole `ui_scene`.
- Take a picture for color, icons, chart shapes, or a last proof, of the `region` you need. Never take one to read words the scene gives.
- Seed data with an app command, not by clicking.

## More

- An app that follows the system's light or dark mode sees dark. Pass `"env": {"EGUI_HEADLESS_THEME": "light"}` to `app_start` to change that.
- `app_log` reads stdout, stderr, and the app's own records: panics, links it opened, text it copied. It shows the last 40 lines of each; one stream with `"since": 0` reads from the start.
- `ui_drag {"from": "w3f9ak2", "to": [400, 120], "frames_at": [0.25, 0.5]}` stops at those parts of the way, 8 at most, with the button down. The reply holds a diff for each stop, then one for the end.
- `ui_resize` keeps to the smallest and largest window the app allows. The reply's first line says when the window took another size than the one you asked for.
- `ui_set_clipboard {"text": "..."}` sets what the next paste reads. Your own clipboard is never touched.
- On a `windows` run, Shift+Delete cuts, Ctrl+Insert copies, and Shift+Insert pastes, as in a Windows window: `ui_press_key {"key": "Insert", "modifiers": ["shift"]}`.
- `ui_drop_files {"paths": ["/tmp/data.csv"]}` drops files on the window.
- Two apps at once: give each `app_start` an `"app"` name, and pass `"app"` on each call.
- `app_start` waits up to `wait_s` seconds (default 45, at most 600). A first `cargo run` can take longer; then it returns `building`.
- `app_stop` ends the app and all it started. On Windows it closes the app's stdin and gives it 3 s to end by itself; one still building is ended at once.
- `ui_find` ignores case, reads any run of spaces or line breaks as one space, and skips marks that draw nothing.
- Links the app opens go to the log. Your browser stays shut.
- When the app stops, its `main` returns as it would after a window closes. eframe's `save` and `on_exit` do not run.

## Setup for other clients

`claude mcp add egui-headless -- egui-headless-mcp` adds the server to Claude Code. For other MCP clients, add this to their server list:

```json
{
  "mcpServers": {
    "egui-headless": { "command": "egui-headless-mcp" }
  }
}
```

The skill in `skills/egui-headless` teaches Claude Code the testing loop. From a clone of the repo:

```sh
mkdir -p ~/.claude/skills && cp -r skills/egui-headless ~/.claude/skills/
```

If the app sets a smallest or largest window in its `NativeOptions`, hand the same viewport over, so a resize keeps to it: `.viewport(native_options.viewport.clone())`.

## The demo

The demo is a small to-do app in `crates/egui-headless/examples/demo.rs`. It has three commands: `seed` (`{"n": 5}` adds 5 sample tasks; every fourth is done), `clear`, and `sheet` (opens a page to write a note on; `{"safe": true}` keeps its button clear of a phone's keyboard). It has tooltips on Help and Details, a hover card over the form from "Open file…", a chart whose hover fades the other bars and shows a small table, and a Help window whose key rows are one button each.

```sh
cargo run --example demo        # in a window
```

From the repo root, start it off screen with `app_start {"command": "cargo", "args": ["run", "--example", "demo"], "size": [640, 480]}`. Add `"cwd"` when the server runs somewhere else.

The demo has planted faults to find:

| Fault | How it shows |
|---|---|
| The open count includes done tasks | Tick a task's box. The count stays the same. No flag catches this; you check the number |
| The footer is too faint | `LOW_CONTRAST` on every scene |
| The task boxes have no names | `UNLABELLED`, with each task's box |
| A task name over 30 letters sits too low | `MISALIGNED`, like "Call the bank about the card fee" after `seed` |
| The Details hover is a wall of words | `HOVER_WALL` when you hover Details: its lead wraps |
| The note page's button sits under the keyboard | `UNDER_BARS` on a `phone` run, after `sheet` and a tap in its field |

The repo's own end-to-end test drives the demo through the MCP server:

```sh
cargo test -p egui-headless-mcp --test e2e -- --ignored demo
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

`EGUI_HEADLESS_SURFACE=phone` names a surface. An app whose stdin is a pipe quits when the pipe closes, so keep it open. Once the port is open, the app writes the ready file:

```json
{"egui_headless":1,"addr":"127.0.0.1:61234","token":"c767fc6fa79e1683c6c33cce30b42fb8","pid":79219,"app":"demo"}
```

These settings work on any app you start, through `env` on `app_start` or your shell:

| Variable | What it sets |
|---|---|
| `EGUI_HEADLESS_SIZE` | The window in points, like `1280x800` |
| `EGUI_HEADLESS_SURFACE` | `phone`, `tablet`, `mac`, or `windows` |
| `EGUI_HEADLESS_PIXELS_PER_POINT` | The screen's scale, 0.25 to 8; `2` is a Retina screen |
| `EGUI_HEADLESS_THEME` | The system theme the app sees: `light` or `dark` |
| `EGUI_HEADLESS_BARS` | `none` runs a phone or tablet with no bars and no keyboard |
| `EGUI_HEADLESS_ADDR` | Where the app listens, like `127.0.0.1:7878`; this machine alone |
| `EGUI_HEADLESS_TOKEN` | The token each request must carry; a random one if unset |

Connect to `addr` over TCP. Send one JSON line per request, with the token, an `id`, and an `op`. Each answer is one line with the same `id`:

```
→ {"token": "c767…", "id": 1, "op": "scene"}
← {"id":1,"ok":true,"text":"scene 1 · 640x480 pt @1x · settled ...","data":{"scene":1,"settled":true}}
→ {"token": "c767…", "id": 2, "op": "click", "target": {"ref": "wkrwas4"}}
→ {"token": "c767…", "id": 3, "op": "click", "target": {"point": [80, 18]}, "observe": "none"}
→ {"token": "c767…", "id": 4, "op": "type_text", "target": {"ref": "wbmdcxp"}, "text": "Pay rent"}
→ {"token": "c767…", "id": 5, "op": "click", "target": {"named": {"name": "Add", "role": "button"}}}
→ {"token": "c767…", "id": 6, "op": "press_key", "key": "Enter"}
→ {"token": "c767…", "id": 7, "op": "command", "name": "seed", "args": {"n": 3}}
```

The ops are `info`, `scene`, `save_scene`, `find`, `edges`, `click`, `tap`, `hold`, `swipe`, `pinch`, `hover`, `hover_many`, `type_text`, `press_key`, `scroll`, `drag`, `drop_files`, `set_clipboard`, `resize`, `screenshot`, `changes`, `wait_for`, `wait_gone`, `command`, and `log`. Each field is in [`protocol.rs`](../crates/egui-headless/src/protocol.rs). A failed answer has `"ok": false` and an `error` kind, like `"error": "ref_gone"`.
