//! The two tools `scripts/match-real-window.sh` needs: a picture from an app running off
//! screen, and a pixel diff of two pictures.
//!
//! ```text
//! match_window shoot <ready.json> <out.png> [x,y;x,y...]   click each point, then save a picture
//! match_window size <picture.png>                          print its width and height in pixels
//! match_window diff <real.png> <offscreen.png> <diff.png>  exit 0 when every pixel matches
//! ```

use egui_headless::protocol::{Envelope, Observe, Ready, Reply, Request, Target};
use image::{Rgba, RgbaImage};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::ExitCode;
use std::time::Duration;

/// Exit codes: the pictures match, they differ, or the tool could not tell.
const SAME: u8 = 0;
const DIFFER: u8 = 1;
const FAILED: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["shoot", ready, out, rest @ ..] => shoot(ready, out, rest.first().copied().unwrap_or("")),
        ["size", picture] => size(picture),
        ["diff", real, offscreen, out] => diff(real, offscreen, out),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("match_window: {e}");
            ExitCode::from(FAILED)
        }
    }
}

const USAGE: &str = "usage: match_window shoot <ready.json> <out.png> [x,y;x,y...] | size <png> | diff <real.png> <offscreen.png> <diff.png>";

fn shoot(ready: &str, out: &str, clicks: &str) -> Result<u8, String> {
    let ready = std::fs::read_to_string(ready).map_err(|e| format!("{ready}: {e}"))?;
    let ready: Ready = serde_json::from_str(&ready).map_err(|e| format!("ready record: {e}"))?;
    let mut wire = Wire::connect(&ready)?;
    for point in clicks.split(';').filter(|p| !p.trim().is_empty()) {
        let target = Target::Point(parse_point(point)?);
        wire.call(Request::Click {
            target,
            button: Default::default(),
            modifiers: Default::default(),
            observe: Observe::None,
            max_ms: 3000,
        })?;
    }
    let reply = wire.call(Request::Screenshot {
        path: Some(absolute(out)?),
        region: None,
        scale: None,
    })?;
    println!("{}", reply.text);
    Ok(SAME)
}

fn parse_point(text: &str) -> Result<[f32; 2], String> {
    let bad = || format!("a click is x,y in points; got {text:?}");
    let (x, y) = text.trim().split_once(',').ok_or_else(bad)?;
    let x = x.trim().parse().map_err(|_| bad())?;
    let y = y.trim().parse().map_err(|_| bad())?;
    Ok([x, y])
}

/// The app saves the picture from its own folder, so it gets a full path.
fn absolute(path: &str) -> Result<String, String> {
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    Ok(here.join(path).to_string_lossy().into_owned())
}

/// One connection to the app: a JSON line out, a JSON line back.
struct Wire {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    token: String,
    next: u64,
}

impl Wire {
    fn connect(ready: &Ready) -> Result<Self, String> {
        let writer = TcpStream::connect(&ready.addr).map_err(|e| format!("{}: {e}", ready.addr))?;
        writer
            .set_read_timeout(Some(Duration::from_secs(60)))
            .map_err(|e| e.to_string())?;
        let reader = BufReader::new(writer.try_clone().map_err(|e| e.to_string())?);
        Ok(Self {
            reader,
            writer,
            token: ready.token.clone(),
            next: 0,
        })
    }

    fn call(&mut self, request: Request) -> Result<Reply, String> {
        self.next += 1;
        let envelope = Envelope {
            token: self.token.clone(),
            id: self.next,
            request,
        };
        let line = serde_json::to_string(&envelope).map_err(|e| e.to_string())?;
        writeln!(self.writer, "{line}").map_err(|e| format!("send: {e}"))?;
        let mut text = String::new();
        self.reader
            .read_line(&mut text)
            .map_err(|e| format!("no reply: {e}"))?;
        let reply: Reply = serde_json::from_str(&text).map_err(|e| format!("reply: {e}"))?;
        match reply.ok {
            true => Ok(reply),
            false => Err(format!("the app refused: {}", reply.text)),
        }
    }
}

fn open(path: &str) -> Result<RgbaImage, String> {
    Ok(image::open(path)
        .map_err(|e| format!("{path}: {e}"))?
        .to_rgba8())
}

fn size(picture: &str) -> Result<u8, String> {
    let image = open(picture)?;
    println!("{} {}", image.width(), image.height());
    Ok(SAME)
}

/// Every pixel equal, or a count, the box they fill, the largest step in one channel, and a
/// picture with each differing pixel in red over a faded copy of the real one.
fn diff(real: &str, offscreen: &str, out: &str) -> Result<u8, String> {
    let (a, b) = (open(real)?, open(offscreen)?);
    if a.dimensions() != b.dimensions() {
        println!(
            "sizes differ: real {:?}, off screen {:?}",
            a.dimensions(),
            b.dimensions()
        );
        return Ok(DIFFER);
    }
    let mut marked = RgbaImage::new(a.width(), a.height());
    let mut count = 0u64;
    let mut worst = 0u8;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in a.enumerate_pixels() {
        let q = b.get_pixel(x, y);
        let step =
            p.0.iter()
                .zip(q.0)
                .map(|(c, d)| c.abs_diff(d))
                .max()
                .unwrap_or(0);
        if step == 0 {
            marked.put_pixel(x, y, faded(*p));
            continue;
        }
        count += 1;
        worst = worst.max(step);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        marked.put_pixel(x, y, Rgba([255, 0, 0, 255]));
    }
    if count == 0 {
        println!("every pixel matches ({}x{})", a.width(), a.height());
        return Ok(SAME);
    }
    marked.save(out).map_err(|e| format!("{out}: {e}"))?;
    println!(
        "{count} pixels differ, in x {x0}-{x1}, y {y0}-{y1}; largest step {worst} of 255; marked in {out}"
    );
    Ok(DIFFER)
}

fn faded(p: Rgba<u8>) -> Rgba<u8> {
    let fade = |c: u8| 255 - (255 - c) / 4;
    Rgba([fade(p[0]), fade(p[1]), fade(p[2]), 255])
}
