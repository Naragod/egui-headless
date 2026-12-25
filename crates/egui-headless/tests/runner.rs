//! The runner from the outside: a real process off screen, driven over the real socket.

mod common;

use common::probe::{BUILD_MS_ENV, FRAME_MS_ENV, IMAGE_AT, MIN_SIZE_ENV, RELEASE_ENV};
use common::{App, Client, READY_FILE, STDERR_FILE, at, by_ref, find, table, with};
use egui_headless::protocol::{ErrorKind, Reply, SIZE_ENV, SURFACE_ENV};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn fade(client: &mut Client) -> f32 {
    let rows = table(
        &client
            .ok(json!({ "op": "scene", "format": "table", "max_ms": 0 }))
            .text,
    );
    find(&rows, "label", "fade ").words["fade ".len()..]
        .parse()
        .expect("a fade value")
}

#[test]
fn a_fade_runs_on_the_real_clock() {
    let app = App::start("probe");
    let mut c = app.client();
    let button = c.ref_of("button", "Fade");
    c.ok(json!({ "op": "click", "target": by_ref(&button), "observe": "none", "max_ms": 0 }));
    std::thread::sleep(Duration::from_millis(100));
    let (first, at_first) = (fade(&mut c), Instant::now());
    std::thread::sleep(Duration::from_millis(300));
    let (second, at_second) = (fade(&mut c), Instant::now());
    // The fade takes 2 s, so it moves by the real time between the reads over 2.
    let expected = at_second.duration_since(at_first).as_secs_f32() / 2.0;
    assert!(first > 0.0 && second > first, "{first} then {second}");
    assert!(
        (second - first - expected).abs() < 0.06,
        "moved {} in real time worth {expected}",
        second - first
    );
}

#[test]
fn the_raw_input_hook_sees_agent_keys() {
    let app = App::start("probe");
    let mut c = app.client();
    c.ok(json!({ "op": "press_key", "key": "A" }));
    c.ok(json!({ "op": "press_key", "key": "Enter", "modifiers": { "shift": true } }));
    find(&c.table(), "label", "keys 2");
}

#[test]
fn every_key_reply_says_where_focus_is() {
    let app = App::start("probe");
    let mut c = app.client();
    let fade = c.ref_of("button", "Fade");
    let moved = c.ok(json!({ "op": "press_key", "key": "Tab" })).text;
    assert!(
        moved.contains(&format!("focus {fade} button \"Fade\" (was none)\n")),
        "{moved}"
    );
    let held = c.ok(json!({ "op": "press_key", "key": "A" })).text;
    assert!(
        held.contains(&format!("focus {fade} button \"Fade\"\n")),
        "{held}"
    );
    let quiet = c
        .ok(json!({ "op": "press_key", "key": "A", "observe": "none" }))
        .text;
    assert!(
        quiet.ends_with(&format!(" · focus {fade} button \"Fade\"")),
        "{quiet}"
    );
}

#[test]
fn the_apps_own_theme_and_style_survive() {
    let app = App::start("probe");
    let mut c = app.client();
    let style = c.command_result("style", json!({}));
    assert_eq!(style["panel_fill"], json!([250, 240, 200]));
    assert_eq!(style["item_spacing"], json!([13.0, 7.0]));
    assert_eq!(style["theme"], "Light");
    let host = match std::env::consts::OS {
        "macos" => "Mac",
        "windows" => "Windows",
        _ => "Nix",
    };
    assert_eq!(style["os"], host);
}

/// Which card or program drew the pictures decides what a green run proves, so the test
/// prints it, and a run that asks for one by name gets that one.
#[test]
fn pictures_come_from_a_named_renderer() {
    let app = App::start("probe");
    let mut c = app.client();
    c.table();
    let renderer = c.command_result("renderer", json!({}));
    println!("renderer: {renderer}");
    assert!(renderer["name"].is_string(), "{renderer}");
    if let Ok(asked) = std::env::var("WGPU_BACKEND") {
        assert_eq!(renderer["backend"], asked, "{renderer}");
    }
    // GitHub's Linux and Windows machines have no graphics card.
    if std::env::var_os("CI").is_some() && !cfg!(target_os = "macos") {
        assert_eq!(renderer["type"], "Cpu", "{renderer}");
    }
}

/// CPU seconds the process has used so far; a reading that fails, fails the test.
#[cfg(target_os = "linux")]
fn cpu_seconds(pid: u32) -> f64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("stat");
    // The name in brackets may hold spaces. After it, user and system time are the 12th and
    // 13th fields, in ticks of 10 ms.
    let (_, fields) = stat.rsplit_once(')').expect("a name in brackets");
    let ticks = fields.split_whitespace().skip(11).take(2);
    ticks.map(|t| t.parse::<f64>().expect("ticks")).sum::<f64>() / 100.0
}

/// CPU seconds the process has used so far; a reading that fails, fails the test.
#[cfg(windows)]
fn cpu_seconds(pid: u32) -> f64 {
    // The cast to a string writes a point in every locale.
    let ask = format!("[string](Get-Process -Id {pid}).CPU");
    said_by("powershell", &["-NoProfile", "-Command", &ask])
        .parse()
        .expect("seconds")
}

/// CPU seconds the process has used so far; a reading that fails, fails the test.
#[cfg(target_os = "macos")]
fn cpu_seconds(pid: u32) -> f64 {
    let time = said_by("ps", &["-o", "time=", "-p", &pid.to_string()]);
    // `[[dd-]hh:]mm:ss.cc`
    let (days, clock) = time
        .split_once('-')
        .map_or((0.0, &*time), |(d, rest)| (d.parse().expect("days"), rest));
    let secs = clock.split(':').fold(0.0, |acc, part| {
        acc * 60.0 + part.parse::<f64>().expect("a clock")
    });
    days * 86_400.0 + secs
}

/// What a command printed, trimmed; a command that fails, fails the test.
#[cfg(not(target_os = "linux"))]
fn said_by(command: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(command)
        .args(args)
        .output()
        .expect(command);
    assert!(out.status.success(), "{command}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
fn an_idle_app_uses_almost_no_cpu() {
    let app = App::start("probe");
    let mut c = app.client();
    c.table();
    std::thread::sleep(Duration::from_millis(500));
    let before = cpu_seconds(app.pid());
    std::thread::sleep(Duration::from_secs(2));
    let used = cpu_seconds(app.pid()) - before;
    // Linux counts in steps of 10 ms and Windows of 16 ms, for user and system time apart, so
    // one short wake there can read as two steps.
    let most = if cfg!(target_os = "macos") {
        0.02
    } else {
        0.05
    };
    assert!(used < most, "{used} s of CPU in 2 s idle");
}

#[test]
fn a_reply_does_not_wait_on_the_network() {
    let app = App::start("probe");
    let mut c = app.client();
    c.table();
    let mut times: Vec<Duration> = (0..40)
        .map(|_| {
            let begin = Instant::now();
            c.ok(json!({ "op": "info" }));
            begin.elapsed()
        })
        .collect();
    times.sort();
    // Half of the calls are over this only when each one waits, as a slow machine slows a few.
    assert!(times[20] < Duration::from_millis(30), "{times:?}");
}

#[test]
fn a_repaint_request_from_another_thread_wakes_the_loop() {
    let app = App::start("probe");
    let mut c = app.client();
    c.command("repaint_later", json!({}));
    std::thread::sleep(Duration::from_millis(1000));
    let ms = c.command_result("wake_delay", json!({}))["ms"]
        .as_u64()
        .expect("a frame saw the request");
    assert!(ms < 150, "the frame came {ms} ms after the request");
}

#[test]
fn panics_are_recorded_and_a_ui_thread_panic_ends_the_app() {
    let mut app = App::start("probe");
    let mut c = app.client();
    c.command("panic_thread", json!({}));
    let log = c.ok(json!({ "op": "log" }));
    assert!(
        log.text.contains("panic")
            && log.text.contains("'worker'")
            && log.text.contains("boom in worker"),
        "{}",
        log.text
    );
    let line = json!({ "token": app.ready.token, "id": 9, "op": "command", "name": "panic_ui" })
        .to_string();
    assert!(
        c.send_line(&line).is_none(),
        "the app should end without a reply"
    );
    let status = app
        .wait_exit(Duration::from_secs(10))
        .expect("the app ended");
    assert_eq!(status.code(), Some(101));
    assert!(
        app.stderr().contains("boom on the ui thread"),
        "{}",
        app.stderr()
    );
}

#[test]
fn the_app_exits_when_stdin_closes() {
    let mut app = App::start("probe");
    app.client().table();
    app.close_stdin();
    let status = app
        .wait_exit(Duration::from_secs(10))
        .expect("the app ended");
    assert!(status.success(), "{status}");
    assert!(app.stderr().contains("stdin closed"), "{}", app.stderr());
}

#[test]
fn bytes_on_stdin_neither_end_the_app_nor_keep_it_up() {
    let mut app = App::start("probe");
    app.write_stdin(b"a line no one reads\n");
    std::thread::sleep(Duration::from_millis(500));
    app.client().table();
    app.write_stdin(b"one more");
    app.close_stdin();
    let status = app.wait_exit(Duration::from_secs(10));
    assert!(status.is_some_and(|s| s.success()), "{status:?}");
}

#[test]
fn an_app_with_no_stdin_stays_up() {
    let app = App::start_from("probe", |c| c.stdin(Stdio::null()));
    let mut c = app.client();
    std::thread::sleep(Duration::from_secs(1));
    c.table();
}

#[test]
fn an_app_still_building_exits_when_stdin_closes() {
    let dir = tempfile::tempdir().expect("dir");
    let mut child = common::command("probe", dir.path(), &[(BUILD_MS_ENV, "15000")])
        .spawn()
        .expect("spawn");
    drop(child.stdin.take());
    let end = Instant::now() + Duration::from_secs(10);
    let mut status = None;
    while status.is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        status = child.try_wait().expect("wait");
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        status.is_some_and(|s| s.success()),
        "the app outlived its stdin"
    );
}

#[test]
fn bad_tokens_and_bad_lines_are_refused() {
    let app = App::start("probe");
    let mut c = Client::connect(&app.ready.addr, "not-the-token");
    c.refused(json!({ "op": "scene" }), ErrorKind::BadToken);
    let r = c.send_line("{ not json").expect("a reply");
    assert_eq!(r.error, Some(ErrorKind::BadRequest));
    let mut good = app.client();
    good.refused(
        json!({ "op": "click", "target": by_ref("wnever") }),
        ErrorKind::BadRequest,
    );
    good.refused(
        json!({ "op": "press_key", "key": "Return!" }),
        ErrorKind::BadRequest,
    );
}

#[test]
fn a_non_loopback_address_refuses_to_start() {
    let dir = tempfile::tempdir().expect("dir");
    let status = common::command(
        "probe",
        dir.path(),
        &[(egui_headless::ADDR_ENV, "0.0.0.0:0")],
    )
    .status()
    .expect("run");
    assert_eq!(status.code(), Some(2));
    let stderr = common::read(&dir.path().join(STDERR_FILE));
    assert!(stderr.contains("loopback"), "{stderr}");
    assert!(!dir.path().join(READY_FILE).exists());
}

#[test]
fn several_connections_work_at_once() {
    let app = App::start("probe");
    let (mut a, mut b) = (app.client(), app.client());
    assert!(a.ok(json!({ "op": "info" })).text.contains("probe"));
    b.table();
    a.table();
}

/// A probe whose Hold button holds the UI thread until a file named `release` appears in the
/// folder this returns.
fn held_probe() -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("dir");
    let release = dir.path().join("release").to_string_lossy().into_owned();
    let app = App::start_with("probe", &[(RELEASE_ENV, release.as_str())]);
    (app, dir)
}

/// Clicks Hold, which holds the UI thread, and returns its reply.
fn hold(c: &mut Client) -> Reply {
    let button = c.ref_of("button", "Hold");
    c.call(json!({ "op": "click", "target": by_ref(&button) }))
}

/// Frees the held thread, then reads until a read answers.
fn release(c: &mut Client, dir: &Path) -> Vec<common::Row> {
    std::fs::write(dir.join("release"), "").expect("release");
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let r = c.call(json!({ "op": "scene", "format": "table" }));
        if r.ok {
            return table(&r.text);
        }
        assert!(
            Instant::now() < end,
            "no read after the release: {}",
            r.text
        );
    }
}

#[test]
fn a_held_ui_thread_replies_ui_blocked_and_recovers() {
    let (app, dir) = held_probe();
    let mut c = app.client();
    let blocked = hold(&mut c);
    assert_eq!(
        blocked.error,
        Some(ErrorKind::UiBlocked),
        "{}",
        blocked.text
    );
    assert_eq!(blocked.data.expect("data")["request"], "running");
    assert!(
        blocked.text.contains("Do not send it again"),
        "{}",
        blocked.text
    );
    // Info and the log answer without the UI thread.
    c.ok(json!({ "op": "info" }));
    c.ok(json!({ "op": "log" }));
    let rows = release(&mut c, dir.path());
    find(&rows, "button", "Hold");
}

#[test]
fn requests_dropped_while_the_thread_is_held_never_run() {
    let (app, dir) = held_probe();
    let mut c = app.client();
    assert_eq!(hold(&mut c).error, Some(ErrorKind::UiBlocked));
    let senders: Vec<_> = (0..2)
        .map(|_| {
            let mut other = app.client();
            std::thread::spawn(move || other.call(json!({ "op": "command", "name": "bump" })))
        })
        .collect();
    for sender in senders {
        let r = sender.join().expect("a reply");
        assert_eq!(r.error, Some(ErrorKind::UiBlocked), "{}", r.text);
        assert_eq!(r.data.expect("data")["request"], "dropped");
        assert!(r.text.contains("nothing happened"), "{}", r.text);
    }
    let rows = release(&mut c, dir.path());
    find(&rows, "label", "bumps 0");
}

#[test]
fn points_off_the_window_are_refused_and_the_app_lives_on() {
    let app = App::start("probe");
    let mut c = app.client();
    let refused = [
        json!({ "op": "click", "target": { "point": [1e39, 0.0] } }),
        json!({ "op": "click", "target": { "point": [1e39, 1e39] } }),
        json!({ "op": "hover", "target": at(-1.0, 5.0) }),
        json!({ "op": "drag", "from": at(5.0, 5.0), "to": at(99_999.0, 5.0) }),
        json!({ "op": "scroll", "target": at(5.0, 5.0), "delta": [0.0, 1e39] }),
        json!({ "op": "drop_files", "paths": ["Cargo.toml"], "at": [1e39, 1.0] }),
    ];
    for request in refused {
        c.refused(request, ErrorKind::BadRequest);
    }
    c.table();
}

#[test]
fn a_picture_past_the_gpu_limit_is_refused_and_the_app_lives_on() {
    let app = App::start("probe");
    let mut c = app.client();
    c.ok(json!({ "op": "resize", "width": 9000.0, "height": 100.0 }));
    let r = c.refused(json!({ "op": "screenshot" }), ErrorKind::BadRequest);
    assert!(r.text.contains("Resize the window"), "{}", r.text);
    c.table();
}

#[test]
fn a_picture_under_one_pixel_is_refused() {
    let app = App::start_with("probe", &[(egui_headless::PIXELS_PER_POINT_ENV, "0.25")]);
    let mut c = app.client();
    c.ok(json!({ "op": "resize", "width": 1.0, "height": 1.0 }));
    c.refused(json!({ "op": "screenshot" }), ErrorKind::BadRequest);
    c.table();
}

fn press(c: &mut Client, extra: Value) -> String {
    let button = c.ref_of("button", "Press me");
    c.ok(with(
        json!({ "op": "click", "target": by_ref(&button) }),
        extra,
    ));
    find(&c.table(), "label", "pressed ").words.clone()
}

#[test]
fn clicks_carry_their_button_and_held_modifiers() {
    let app = App::start("probe");
    let mut c = app.client();
    assert_eq!(press(&mut c, json!({})), "pressed primary");
    assert_eq!(
        press(&mut c, json!({ "button": "secondary" })),
        "pressed secondary"
    );
    assert_eq!(
        press(&mut c, json!({ "button": "middle" })),
        "pressed middle"
    );
    assert_eq!(
        press(&mut c, json!({ "modifiers": { "shift": true } })),
        "pressed primary shift"
    );
}

#[test]
fn a_click_on_a_ref_under_a_box_that_takes_its_clicks_is_refused() {
    let app = App::start("probe");
    let mut c = app.client();
    let under = c.ref_of("button", "Under band");
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(&under) }),
        ErrorKind::BadRequest,
    );
    assert!(
        refused.text.contains("lies under") && refused.text.contains("takes the click"),
        "{}",
        refused.text
    );
    find(&c.table(), "label", "pressed nothing");
}

#[test]
fn a_click_on_a_list_ref_lands_on_its_own_room_or_is_refused() {
    let app = App::start("probe");
    let mut c = app.client();
    let roomy = c.ref_of("list", "Roomy list");
    c.click(&roomy);
    find(&c.table(), "label", "pressed roomy list");
    let full = c.ref_of("list", "Full list");
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(&full) }),
        ErrorKind::BadRequest,
    );
    assert!(
        refused.text.contains("names a list") && refused.text.contains("click a row in it"),
        "{}",
        refused.text
    );
    find(&c.table(), "label", "pressed roomy list");
}

#[test]
fn a_scroll_or_a_drop_on_a_list_lands_whatever_row_takes_its_clicks() {
    let app = App::start("probe");
    let mut c = app.client();
    let list = c.ref_of("list", "Full list");
    c.ok(json!({ "op": "scroll", "target": by_ref(&list), "delta": [0.0, -30.0] }));
    c.ok(json!({ "op": "drag", "from": at(700.0, 700.0), "to": by_ref(&list) }));
}

/// The colour of a saved picture where the probe draws its image.
fn colour_at_the_image(c: &mut Client, dir: &Path) -> [u8; 4] {
    let path = dir.join("image.png");
    c.ok(json!({ "op": "screenshot", "path": path }));
    colour_in(&path)
}

fn colour_in(picture: &Path) -> [u8; 4] {
    let picture = image::open(picture).expect("a picture").to_rgba8();
    picture.get_pixel(IMAGE_AT.x as u32, IMAGE_AT.y as u32).0
}

#[test]
fn a_picture_shows_an_image_dropped_in_the_frame_that_drew_it() {
    let app = App::start("probe");
    let mut c = app.client();
    c.command("image", json!({ "side": 100 }));
    assert_eq!(colour_at_the_image(&mut c, &app.dir()), [255, 0, 0, 255]);
}

#[test]
fn a_held_picture_shows_an_image_dropped_in_the_frame_that_drew_it() {
    let app = App::start_with("probe", &[(SURFACE_ENV, "windows")]);
    let mut c = app.client();
    c.command("image", json!({ "side": 100 }));
    let path = app.dir().join("held.png");
    c.ok(json!({ "op": "hold", "target": at(600.0, 700.0), "ms": 100, "path": path }));
    assert_eq!(colour_in(&path), [255, 0, 0, 255]);
}

#[test]
fn an_app_that_dropped_an_image_in_its_last_frame_exits_clean() {
    let mut app = App::start("probe");
    app.client().command("image", json!({ "side": 100 }));
    app.close_stdin();
    let status = app.wait_exit(Duration::from_secs(10));
    let status = status.expect("the app ended");
    assert!(status.success(), "{status}: {}", app.stderr());
}

#[test]
fn an_image_as_wide_as_the_gpu_takes_loads() {
    let app = App::start("probe");
    let mut c = app.client();
    // Past the 2,048 px egui allows until it is told the GPU's own limit.
    c.command("image", json!({ "side": 4000 }));
    assert_eq!(colour_at_the_image(&mut c, &app.dir()), [255, 0, 0, 255]);
}

#[test]
fn a_hover_reaches_the_widget_and_its_cursor_shows() {
    let app = App::start("probe");
    let mut c = app.client();
    let button = c.ref_of("button", "Hover me");
    c.ok(json!({ "op": "hover", "target": by_ref(&button) }));
    find(&c.table(), "label", "hovered true");
    let log = c.ok(json!({ "op": "log" })).text;
    assert!(log.contains("cursor PointingHand"), "{log}");
}

#[test]
fn a_hover_waits_out_the_tooltip_delay() {
    let app = App::start("probe");
    let mut c = app.client();
    let button = c.ref_of("button", "Hover me");
    c.ok(json!({ "op": "scene" }));
    let diff = c
        .ok(json!({ "op": "hover", "target": by_ref(&button) }))
        .text;
    assert!(diff.contains("Probe tip"), "{diff}");
    let tip = diff.lines().last().unwrap_or_default();
    assert!(
        tip.starts_with("tooltip: \"Probe tip\" · y")
            && tip.contains(&format!("pt below {button} button \"Hover me\"")),
        "{diff}"
    );
    let again = c
        .ok(json!({ "op": "hover", "target": by_ref(&button) }))
        .text;
    assert!(
        again.contains("no changes\ntooltip: \"Probe tip\""),
        "the same tooltip still names itself: {again}"
    );
    let away = c
        .ok(json!({ "op": "hover", "target": at(1.0, 1.0), "observe": "none" }))
        .text;
    assert!(away.ends_with("\ntooltip: none"), "{away}");
}

#[test]
fn links_copies_and_window_commands_reach_the_log_and_the_header() {
    let app = App::start("probe");
    let mut c = app.client();
    let (link, copy) = (c.ref_of("button", "Link"), c.ref_of("button", "Copy"));
    // A silent step keeps its notes for the next whole read.
    c.ok(json!({ "op": "click", "target": by_ref(&link), "observe": "none" }));
    let header = c
        .ok(json!({ "op": "click", "target": by_ref(&copy), "observe": "scene" }))
        .text;
    assert!(header.contains("probe text"), "{header}");
    assert!(header.contains("https://example.com/docs"), "{header}");
    for words in ["Copy image", "Title"] {
        let r = c.ref_of("button", words);
        c.ok(json!({ "op": "click", "target": by_ref(&r), "observe": "none" }));
    }
    let log = c.ok(json!({ "op": "log" })).text;
    for line in [
        "open_url https://example.com/docs",
        "copy probe text",
        "copy_image 2x3 px",
        "viewport Title(\"Probe two\")",
    ] {
        assert!(log.contains(line), "no {line} in: {log}");
    }
}

#[test]
fn the_output_hook_runs_each_frame_and_the_theme_setting_reaches_egui() {
    let app = App::start("probe");
    let mut c = app.client();
    let hooks = c.command_result("hooks", json!({}));
    assert!(hooks["outputs"].as_u64().expect("a count") > 0, "{hooks}");
    assert_eq!(hooks["system_theme"], Value::Null);
    let light = App::start_with("probe", &[(egui_headless::THEME_ENV, "light")]);
    let hooks = light.client().command_result("hooks", json!({}));
    assert_eq!(hooks["system_theme"], "Light");
}

#[test]
fn the_apps_zoom_shrinks_the_points_and_keeps_the_window() {
    let app = App::start_with("probe", &[(SIZE_ENV, "640x480")]);
    let mut c = app.client();
    c.command("zoom", json!({ "factor": 1.25 }));
    let header = c.ok(json!({ "op": "scene" })).text;
    let header = header.lines().next().expect("a header");
    assert!(
        header.contains("512x384 pt (640x480 px) @1.25x"),
        "{header}"
    );
    let picture = c.ok(json!({ "op": "screenshot" })).text;
    assert!(picture.starts_with("640x480 px"), "{picture}");
    let refused = c.refused(
        json!({ "op": "click", "target": at(600.0, 5.0) }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("512x384"), "{}", refused.text);
}

/// The window size a scene's header names.
fn window_size(c: &mut Client) -> String {
    let scene = c.ok(json!({ "op": "scene" })).text;
    scene.split(" · ").nth(1).expect("a size").to_owned()
}

#[test]
fn a_resize_keeps_to_the_apps_window_limits_and_says_so() {
    let app = App::start_with("probe", &[(SIZE_ENV, "200x100"), (MIN_SIZE_ENV, "300x200")]);
    let mut c = app.client();
    assert_eq!(
        window_size(&mut c),
        "300x200 pt @1x",
        "a window starts no smaller"
    );
    let reply = c
        .ok(json!({ "op": "resize", "width": 250.0, "height": 400.0 }))
        .text;
    assert!(reply.contains("300x400"), "{reply}");
    assert!(reply.contains("smallest"), "{reply}");
    assert_eq!(window_size(&mut c), "300x400 pt @1x");
    c.command("min_size", json!({ "width": 500.0, "height": 450.0 }));
    assert_eq!(
        window_size(&mut c),
        "500x450 pt @1x",
        "a window grows to a new minimum"
    );
    c.ok(json!({ "op": "resize", "width": 400.0, "height": 600.0 }));
    assert_eq!(window_size(&mut c), "500x600 pt @1x");
    c.command("min_size", json!({ "width": 0.0, "height": 0.0 }));
    let reply = c
        .ok(json!({ "op": "resize", "width": 400.0, "height": 300.0 }))
        .text;
    assert!(
        !reply.contains("smallest"),
        "a zero minimum lifts the limit: {reply}"
    );
    assert_eq!(window_size(&mut c), "400x300 pt @1x");
    c.command("max_size", json!({ "width": 350.0, "height": 900.0 }));
    assert_eq!(
        window_size(&mut c),
        "350x300 pt @1x",
        "a window shrinks to a new maximum"
    );
    let reply = c
        .ok(json!({ "op": "resize", "width": 500.0, "height": 400.0 }))
        .text;
    assert!(reply.contains("largest"), "{reply}");
    assert_eq!(window_size(&mut c), "350x400 pt @1x");
}

#[test]
fn a_wait_narrows_to_a_role_and_a_region() {
    let app = App::start("probe");
    let mut c = app.client();
    let button = find(&c.table(), "button", "Hover me").clone();
    let wait = |role: Value, region: Value| json!({ "op": "wait_for", "text": "hover me", "role": role, "region": region, "max_ms": 200 });
    c.ok(wait(json!("button"), Value::Null));
    c.refused(wait(json!("label"), Value::Null), ErrorKind::Timeout);
    let over = json!([button.x, button.y, button.w, button.h]);
    c.ok(wait(Value::Null, over));
    let below = json!([button.x, button.y + 100.0, button.w, button.h]);
    let refused = c.refused(wait(json!("button"), below), ErrorKind::Timeout);
    assert!(refused.text.contains("button"), "{}", refused.text);
}

#[test]
fn a_hover_on_a_ref_under_a_tooltip_card_lands_on_its_centre() {
    let app = App::start("probe");
    let mut c = app.client();
    let (card, under) = (c.ref_of("button", "Card"), c.ref_of("button", "Under card"));
    let opened = c.ok(json!({ "op": "hover", "target": by_ref(&card) })).text;
    assert!(
        opened.contains("\ntooltip: \"Card tip\" · ") && opened.contains("pt wide"),
        "{opened}"
    );
    // The card lies over the button beside the one it is shown for: by design, no fault.
    assert!(!opened.contains("COVERED"), "{opened}");
    let moved = c
        .ok(json!({ "op": "hover", "target": by_ref(&under) }))
        .text;
    assert!(moved.ends_with("\ntooltip: none"), "{moved}");
    assert!(moved.contains("Card tip"), "the card went: {moved}");
}

#[test]
fn a_hover_after_a_click_still_waits_out_the_tooltip_delay() {
    let app = App::start("probe");
    let mut c = app.client();
    let (hover, press) = (
        c.ref_of("button", "Hover me"),
        c.ref_of("button", "Press me"),
    );
    c.ok(json!({ "op": "click", "target": by_ref(&press), "observe": "none" }));
    let tip = c
        .ok(json!({ "op": "hover", "target": by_ref(&hover) }))
        .text;
    assert!(tip.contains("\ntooltip: \"Probe tip\""), "{tip}");
}

#[test]
fn a_hover_waits_out_the_tooltip_when_frames_run_slow() {
    let app = App::start_with("probe", &[(FRAME_MS_ENV, "120")]);
    let mut c = app.client();
    let hover = c.ref_of("button", "Hover me");
    let tip = c
        .ok(json!({ "op": "hover", "target": by_ref(&hover), "max_ms": 5000 }))
        .text;
    assert!(tip.contains("\ntooltip: \"Probe tip\""), "{tip}");
}

#[test]
fn many_hovers_come_back_in_one_reply_each_with_its_card() {
    let app = App::start("probe");
    let mut c = app.client();
    let (hover, card) = (c.ref_of("button", "Hover me"), c.ref_of("button", "Card"));
    let targets = json!([
        by_ref(&hover),
        by_ref(&card),
        at(2.0, 2.0),
        by_ref("wnone00")
    ]);
    let reply = c.ok(json!({ "op": "hover_many", "targets": targets }));
    let lines: Vec<&str> = reply.text.lines().collect();
    assert!(
        lines[0].starts_with("scene ") && lines[0].ends_with(" · 4 hovers"),
        "{}",
        reply.text
    );
    assert!(
        lines[1].starts_with(&format!("1 {hover}: \"Probe tip\" · y"))
            && lines[1].contains(" pt wide · 1 line · ")
            && lines[1].ends_with(&format!("below {hover} button \"Hover me\"")),
        "{}",
        reply.text
    );
    assert!(
        lines[2].starts_with(&format!("2 {card}: \"Card tip\" · ")),
        "{}",
        reply.text
    );
    assert_eq!(lines[3], "3 2,2: no tooltip", "{}", reply.text);
    assert!(
        lines[4].starts_with("4 wnone00: bad_request: "),
        "{}",
        reply.text
    );
    // The next diff runs from the last hover, and lists no tooltip the reply named as seen.
    let number = lines[0].split(' ').nth(1).expect("a scene number");
    let after = c.ok(json!({ "op": "hover", "target": at(2.0, 2.0) })).text;
    assert!(
        after.starts_with(&format!(
            "scene {} since {number} ",
            number.parse::<u64>().expect("n") + 1
        )),
        "{after}"
    );
    assert!(
        !after.contains("Probe tip") && !after.contains("Card tip"),
        "{after}"
    );
}

#[test]
fn a_chart_painted_on_one_named_box_lists_its_words_and_bars() {
    let app = App::start("probe");
    let mut c = app.client();
    let part = c
        .ok(json!({ "op": "scene", "region": [880, 0, 400, 200] }))
        .text;
    assert!(
        part.contains(":button \"Spending: Rent, Food\" @900-1200"),
        "{part}"
    );
    for words in [
        "\"Rent\" @966-",
        "\"60%\" @966-",
        "\"Food\" @1106-",
        "\"40%\" @1106-",
    ] {
        assert!(part.contains(&format!("text {words}")), "{words}: {part}");
    }
    for bar in ["@920-960", "@1060-1100"] {
        assert!(
            part.contains(&format!("y60 | shape 40x100 \"\" {bar}")),
            "{bar}: {part}"
        );
    }
}

fn on(surface: &str) -> App {
    App::start_with("probe", &[(SURFACE_ENV, surface)])
}

fn assert_size(c: &mut Client, size: &str) {
    let scene = c.ok(json!({ "op": "scene" })).text;
    assert!(scene.contains(&format!(" · phone · {size} pt")), "{scene}");
}

#[test]
fn a_surface_sets_the_os_the_app_sees_and_names_itself() {
    for (surface, os, size) in [
        ("phone", "Android", "360x780 pt"),
        ("tablet", "Android", "753x1205 pt"),
        ("windows", "Windows", "1280x800 pt"),
        ("mac", "Mac", "1280x800 pt"),
    ] {
        let app = on(surface);
        let mut c = app.client();
        assert_eq!(c.command_result("style", json!({}))["os"], os, "{surface}");
        let scene = c.ok(json!({ "op": "scene" })).text;
        let head = scene.lines().next().expect("a header");
        assert!(head.contains(&format!(" · {surface} · {size}")), "{head}");
        let info = c.ok(json!({ "op": "info" }));
        assert_eq!(info.data.expect("data")["surface"], surface);
    }
}

#[test]
fn a_run_with_no_surface_names_none() {
    let app = App::start("probe");
    let mut c = app.client();
    let scene = c.ok(json!({ "op": "scene" })).text;
    assert!(scene.contains(" · 1280x800 pt"), "{scene}");
    assert_eq!(scene.matches(" · mac").count(), 0, "{scene}");
    let info = c.ok(json!({ "op": "info" })).data.expect("data");
    assert_eq!(info["surface"], Value::Null);
}

#[test]
fn a_phone_ignores_the_apps_window_limits_and_still_resizes() {
    let app = App::start_with(
        "probe",
        &[(SURFACE_ENV, "phone"), (MIN_SIZE_ENV, "900x600")],
    );
    let mut c = app.client();
    assert_size(&mut c, "360x780");
    c.command("min_size", json!({ "width": 800.0, "height": 700.0 }));
    assert_size(&mut c, "360x780");
    c.ok(json!({ "op": "resize", "width": 780.0, "height": 360.0 }));
    assert_size(&mut c, "780x360");
}

#[test]
fn a_size_setting_wins_over_the_surface() {
    let app = App::start_with("probe", &[(SURFACE_ENV, "phone"), (SIZE_ENV, "412x915")]);
    assert_size(&mut app.client(), "412x915");
}

#[test]
fn the_shortcut_key_follows_the_surface() {
    for (surface, words) in [
        ("windows", "Ctrl+J got ctrl"),
        ("phone", "Ctrl+J got ctrl"),
        ("mac", "Cmd+J got cmd"),
    ] {
        let app = on(surface);
        let mut c = app.client();
        c.ok(json!({ "op": "press_key", "key": "J", "modifiers": { "command": true } }));
        assert_eq!(c.command_result("shortcut", json!({})), words, "{surface}");
    }
}

#[test]
fn typing_appends_on_a_surface_with_ctrl() {
    let app = App::start_with("demo", &[(SURFACE_ENV, "windows")]);
    let mut c = app.client();
    let field = c.ref_of("textinput", "New task");
    for text in ["Pay ", "rent"] {
        c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": text }));
    }
    assert_eq!(find(&c.table(), "textinput", "New task").value, "Pay rent");
}

/// Saves the scene in a folder the app has yet to make, and reads the file back.
fn saved(app: &App, c: &mut Client) -> (Reply, Value) {
    let file = app.dir().join("made for it").join("s.json");
    let reply = c.ok(json!({ "op": "save_scene", "path": file }));
    let text = common::read(&file);
    (reply, serde_json::from_str(&text).expect("json"))
}

/// The value of `name` on the widget with these words.
fn saved_ref(scene: &Value, words: &str) -> String {
    let mut widgets = scene["widgets"].as_array().expect("widgets").iter();
    let found = widgets.find(|w| w["name"] == words);
    let found = found.unwrap_or_else(|| panic!("no {words:?} in {scene:#}"));
    found["ref"].as_str().expect("a ref").to_owned()
}

#[test]
fn a_saved_scene_tells_what_the_table_tells() {
    for name in ["demo", "probe"] {
        let app = App::start(name);
        let mut c = app.client();
        let (reply, scene) = saved(&app, &mut c);
        let text = c
            .ok(json!({ "op": "scene", "format": "table", "full": true }))
            .text;
        let words = |v: &Value| match v.as_str().unwrap_or_default() {
            "" => "-".to_owned(),
            v => v.replace('\n', "\\n"),
        };
        let whole = |v: &Value| format!("{:.0}", v.as_f64().expect("a number"));
        let lines: Vec<String> = scene["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .filter(|w| !w["states"].to_string().contains("hidden\""))
            .filter(|w| !w["states"].to_string().contains("unpainted"))
            .map(|w| {
                let drawn = if w["drawn"].is_null() {
                    "name"
                } else {
                    "drawn"
                };
                let states: Vec<&str> = w["states"]
                    .as_array()
                    .expect("states")
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                let place = w["in"].as_str().expect("in");
                [
                    words(&w["ref"]),
                    words(&w["role"]),
                    words(&w[drawn]),
                    words(&w["value"]),
                    whole(&w["rect"][0]),
                    whole(&w["rect"][1]),
                    whole(&w["rect"][2]),
                    whole(&w["rect"][3]),
                    words(&json!(states.join(","))),
                    (if place.is_empty() { "page" } else { place }).to_owned(),
                ]
                .join("\t")
            })
            .collect();
        let rows: Vec<&str> = text
            .lines()
            .filter(|l| l.matches('\t').count() == 9)
            .collect();
        assert_eq!(lines, rows[1..], "{name}");
        let flags = scene["flags"].as_array().expect("flags").len();
        assert_eq!(flags, text.lines().filter(|l| l.starts_with("! ")).count());
        let data = reply.data.expect("data");
        assert_eq!(data["scene"], scene["scene"]);
        assert!(data["path"].as_str().expect("a path").ends_with("s.json"));
        let count = scene["widgets"].as_array().expect("widgets").len();
        assert!(
            reply.text.contains(&format!("{count} widgets")),
            "{}",
            reply.text
        );
    }
}

#[test]
fn a_ref_from_a_saved_scene_works_in_the_next_call() {
    // One of several alike is refused by a ref no reply of the run has shown.
    let app = App::start("edge");
    let mut c = app.client();
    let (reply, scene) = saved(&app, &mut c);
    let twin = saved_ref(&scene, "Twin");
    assert!(!reply.text.contains(&twin), "{}", reply.text);
    let clicked = c.click(&twin).text;
    assert!(!clicked.contains("had not shown"), "{clicked}");
    assert!(clicked.contains("twins clicked: 1"), "{clicked}");
}

#[test]
fn the_next_diff_is_what_it_would_be_without_the_save() {
    let diff = |save: bool| {
        let app = App::start("probe");
        let mut c = app.client();
        let copy = c.ref_of("button", "Copy");
        let press = c.ref_of("button", "Press me");
        for r in [&copy, &press] {
            c.ok(json!({ "op": "click", "target": by_ref(r), "observe": "none" }));
        }
        if save {
            saved(&app, &mut c);
        }
        let text = c.ok(json!({ "op": "changes" })).text;
        // The first line counts reads and times the frame.
        text.split_once('\n').expect("rows").1.to_owned()
    };
    let plain = diff(false);
    assert!(plain.contains("copied \"probe text\""), "{plain}");
    assert!(plain.contains("pressed primary"), "{plain}");
    assert_eq!(diff(true), plain);
}

#[test]
fn a_scene_that_cannot_be_saved_says_so() {
    let app = App::start("probe");
    let file = app.dir().join("a file");
    std::fs::write(&file, "x").expect("write");
    let save = json!({ "op": "save_scene", "path": file.join("s.json") });
    let failed = app.client().refused(save, ErrorKind::Io).text;
    assert!(failed.starts_with("could not save"), "{failed}");
}
