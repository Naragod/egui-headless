//! One loopback connection to one app: an `Envelope` line out, its `Reply` line back.

use std::net::SocketAddr;
use std::time::Duration;

use egui_headless::protocol::{Envelope, PROTOCOL_VERSION, Ready, Reply, Request};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// The longest reply line read, well above a large screenshot, so a stuck peer cannot fill
/// memory.
const MAX_REPLY: u64 = 64 * 1024 * 1024;

/// Why a call got no reply.
#[derive(Debug, PartialEq)]
pub enum CallError {
    /// Nothing came back in time.
    Timeout(Duration),
    /// The app closed the connection before it replied.
    Closed,
    /// Connecting, writing, or reading failed, or the reply line was not a `Reply`.
    Io(String),
}

/// Checks a ready record before anything connects to it.
pub fn check_ready(ready: &Ready) -> Result<SocketAddr, String> {
    if ready.egui_headless != PROTOCOL_VERSION {
        return Err(format!(
            "the app speaks wire version {}, this server speaks {PROTOCOL_VERSION}; use matching egui-headless and egui-headless-mcp versions",
            ready.egui_headless
        ));
    }
    // kill(0, ..) and a pid past i32::MAX both name something other than the app.
    if ready.pid == 0 || i32::try_from(ready.pid).is_err() {
        return Err(format!(
            "the ready file's pid {} is not a process",
            ready.pid
        ));
    }
    let addr: SocketAddr = ready
        .addr
        .parse()
        .map_err(|_| format!("the app's address {:?} is not an ip:port", ready.addr))?;
    if !addr.ip().is_loopback() {
        return Err(format!(
            "the app listens on {addr}, which is not loopback; refusing to connect"
        ));
    }
    Ok(addr)
}

/// A connection that opens on first use and again after a drop.
pub struct Conn {
    addr: SocketAddr,
    token: String,
    next_id: u64,
    stream: Option<BufReader<TcpStream>>,
}

impl Conn {
    pub fn new(ready: &Ready) -> Result<Self, String> {
        Ok(Self {
            addr: check_ready(ready)?,
            token: ready.token.clone(),
            next_id: 0,
            stream: None,
        })
    }

    /// Sends one request and waits up to `wait` for its reply. A request is never sent twice:
    /// a close after the write cannot tell "never read" from "ran, then closed".
    pub async fn call(&mut self, request: &Request, wait: Duration) -> Result<Reply, CallError> {
        self.next_id += 1;
        let id = self.next_id;
        let line = envelope_line(&self.token, id, request).map_err(CallError::Io)?;
        let result = timeout(wait, self.exchange(&line, id))
            .await
            .unwrap_or(Err(CallError::Timeout(wait)));
        if result.is_err() {
            // A late reply would land on the next request, so the connection goes.
            self.stream = None;
        }
        result
    }

    async fn exchange(&mut self, line: &str, id: u64) -> Result<Reply, CallError> {
        let stream = self.connected().await?;
        stream
            .get_mut()
            .write_all(line.as_bytes())
            .await
            .map_err(closed_or_io)?;
        let mut buf = String::new();
        loop {
            buf.clear();
            read_reply_line(stream, &mut buf, MAX_REPLY).await?;
            let reply: Reply = serde_json::from_str(buf.trim_end()).map_err(|e| {
                CallError::Io(format!("the app sent a line that is not a reply: {e}"))
            })?;
            if reply.id == id {
                return Ok(reply);
            }
        }
    }

    async fn connected(&mut self) -> Result<&mut BufReader<TcpStream>, CallError> {
        let addr = self.addr;
        match &mut self.stream {
            Some(stream) => Ok(stream),
            empty @ None => Ok(empty.insert(open(addr).await?)),
        }
    }
}

/// One line of at most `cap` bytes into `buf`.
async fn read_reply_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut String,
    cap: u64,
) -> Result<(), CallError> {
    let read = reader
        .take(cap)
        .read_line(buf)
        .await
        .map_err(closed_or_io)?;
    match (read, buf.ends_with('\n')) {
        (0, _) => Err(CallError::Closed),
        (_, false) if read as u64 >= cap => Err(CallError::Io(format!(
            "the app sent a reply longer than {cap} bytes"
        ))),
        _ => Ok(()),
    }
}

async fn open(addr: SocketAddr) -> Result<BufReader<TcpStream>, CallError> {
    let stream = match timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => return Err(CallError::Io(format!("cannot connect to {addr}: {e}"))),
        Err(_) => {
            return Err(CallError::Io(format!(
                "no answer from {addr} in {} s",
                CONNECT_TIMEOUT.as_secs()
            )));
        }
    };
    stream
        .set_nodelay(true)
        .map_err(|e| CallError::Io(e.to_string()))?;
    Ok(BufReader::new(stream))
}

fn envelope_line(token: &str, id: u64, request: &Request) -> Result<String, String> {
    let envelope = Envelope {
        token: token.to_owned(),
        id,
        request: request.clone(),
    };
    serde_json::to_string(&envelope)
        .map(|line| line + "\n")
        .map_err(|e| e.to_string())
}

fn closed_or_io(e: std::io::Error) -> CallError {
    use std::io::ErrorKind::*;
    match e.kind() {
        BrokenPipe | ConnectionReset | ConnectionAborted | UnexpectedEof => CallError::Closed,
        _ => CallError::Io(e.to_string()),
    }
}

/// How long a request may take before the call gives up: its own wait, once more for each
/// stop a drag or swipe makes and each target a hover list names, the time a finger holds,
/// plus room for slow frames: one second for each hover's own frames, and ten for the rest.
pub fn reply_wait(request: &Request) -> Duration {
    let (waits, frames) = match request {
        Request::Drag { frames_at, .. } | Request::Swipe { frames_at, .. } => {
            (frames_at.len() as u64 + 1, 0)
        }
        Request::HoverMany { targets, .. } => (targets.len() as u64, targets.len() as u64),
        _ => (1, 0),
    };
    let max_ms = match request {
        Request::Scene { max_ms, .. }
        | Request::SaveScene { max_ms, .. }
        | Request::Click { max_ms, .. }
        | Request::Tap { max_ms, .. }
        | Request::Hold { max_ms, .. }
        | Request::Swipe { max_ms, .. }
        | Request::Pinch { max_ms, .. }
        | Request::Hover { max_ms, .. }
        | Request::HoverMany { max_ms, .. }
        | Request::TypeText { max_ms, .. }
        | Request::PressKey { max_ms, .. }
        | Request::Scroll { max_ms, .. }
        | Request::Drag { max_ms, .. }
        | Request::DropFiles { max_ms, .. }
        | Request::Changes { max_ms }
        | Request::WaitFor { max_ms, .. }
        | Request::WaitGone { max_ms, .. }
        | Request::Reveal { max_ms, .. }
        | Request::Command { max_ms, .. } => *max_ms,
        Request::Info
        | Request::Edges { .. }
        | Request::Find { .. }
        | Request::SetClipboard { .. }
        | Request::Resize { .. }
        | Request::Screenshot { .. }
        | Request::Log { .. } => 0,
    };
    let held = match request {
        Request::Hold { ms, .. } => *ms,
        _ => 0,
    };
    Duration::from_millis(max_ms * waits + held) + Duration::from_secs(10 + frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_headless::protocol::{Observe, Target};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    fn ready(addr: &str) -> Ready {
        Ready {
            egui_headless: PROTOCOL_VERSION,
            addr: addr.into(),
            token: "t".into(),
            pid: 1,
            app: "a".into(),
        }
    }

    #[test]
    fn refuses_a_non_loopback_address() {
        let err = check_ready(&ready("192.168.1.5:4000")).expect_err("must refuse");
        assert!(err.contains("not loopback"), "{err}");
        assert!(check_ready(&ready("[::1]:4000")).is_ok());
        assert!(check_ready(&ready("localhost:4000")).is_err());
    }

    #[test]
    fn refuses_a_pid_that_names_no_process() {
        for pid in [0, u32::MAX] {
            let mut r = ready("127.0.0.1:4000");
            r.pid = pid;
            assert!(check_ready(&r).expect_err("must refuse").contains("pid"));
        }
    }

    #[test]
    fn refuses_another_wire_version() {
        let mut r = ready("127.0.0.1:4000");
        r.egui_headless = PROTOCOL_VERSION + 1;
        assert!(
            check_ready(&r)
                .expect_err("must refuse")
                .contains("wire version")
        );
    }

    /// Answers each line with an ok reply echoing its id.
    async fn echo_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut stream = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let env: Envelope = serde_json::from_str(&line).expect("envelope");
                    let reply = serde_json::to_string(&Reply::ok(env.id, format!("{}", env.id)))
                        .expect("json")
                        + "\n";
                    stream
                        .get_mut()
                        .write_all(reply.as_bytes())
                        .await
                        .expect("write");
                }
            }
        });
        addr
    }

    #[tokio::test]
    async fn keeps_one_connection_for_many_calls() {
        let mut conn = Conn::new(&ready(&echo_server().await)).expect("conn");
        for id in 1..=3 {
            let reply = conn
                .call(&Request::Info, Duration::from_secs(2))
                .await
                .expect("reply");
            assert_eq!(reply.id, id);
        }
    }

    /// Answers the first line, then reads the second and closes without a reply, as an app
    /// that ran a request and then died would. Counts the lines it read.
    async fn closes_after_one_reply() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = seen.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let env: Envelope = serde_json::from_str(&line).expect("envelope");
                    line.clear();
                    if counter.fetch_add(1, Ordering::SeqCst) > 0 {
                        break;
                    }
                    let reply = serde_json::to_string(&Reply::ok(env.id, "")).expect("json");
                    let _ = stream.get_mut().write_all((reply + "\n").as_bytes()).await;
                }
            }
        });
        (addr, seen)
    }

    #[tokio::test]
    async fn a_close_after_the_send_is_never_sent_again() {
        let (addr, seen) = closes_after_one_reply().await;
        let mut conn = Conn::new(&ready(&addr)).expect("conn");
        let wait = Duration::from_secs(2);
        assert!(conn.call(&Request::Info, wait).await.expect("reply").ok);
        assert_eq!(
            conn.call(&Request::Info, wait).await,
            Err(CallError::Closed)
        );
        assert_eq!(seen.load(Ordering::SeqCst), 2);
        assert!(conn.call(&Request::Info, wait).await.is_err());
        assert_eq!(
            seen.load(Ordering::SeqCst),
            3,
            "the next call opens a fresh connection"
        );
    }

    #[tokio::test]
    async fn a_reply_line_past_the_cap_is_refused() {
        let mut buf = String::new();
        let mut long: &[u8] = b"0123456789\n";
        let err = read_reply_line(&mut long, &mut buf, 4)
            .await
            .expect_err("too long");
        assert!(matches!(err, CallError::Io(why) if why.contains("longer than 4")));
        buf.clear();
        let mut short: &[u8] = b"012\nnext";
        read_reply_line(&mut short, &mut buf, 4)
            .await
            .expect("fits");
        assert_eq!(buf, "012\n");
    }

    #[tokio::test]
    async fn times_out_on_a_silent_app() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        tokio::spawn(async move {
            let held = listener.accept().await;
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(held);
        });
        let mut conn = Conn::new(&ready(&addr)).expect("conn");
        let wait = Duration::from_millis(100);
        assert_eq!(
            conn.call(&Request::Info, wait).await,
            Err(CallError::Timeout(wait))
        );
    }

    #[test]
    fn the_reply_wait_covers_the_request_wait() {
        let target = || Target::Point([1.0, 1.0]);
        let scene = Request::Scene {
            format: Default::default(),
            root: None,
            region: None,
            min_severity: Default::default(),
            full: false,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&scene), Duration::from_secs(15));
        let save = Request::SaveScene {
            path: "s.json".into(),
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&save), Duration::from_secs(15));
        assert_eq!(reply_wait(&Request::Info), Duration::from_secs(10));
        let drag = Request::Drag {
            from: target(),
            to: Target::Point([9.0, 9.0]),
            frames_at: vec![0.25, 0.5],
            observe: Observe::Diff,
            max_ms: 2000,
        };
        assert_eq!(
            reply_wait(&drag),
            Duration::from_secs(16),
            "each stop settles too"
        );
        let hold = Request::Hold {
            target: target(),
            ms: 9000,
            path: None,
            observe: Observe::Diff,
            max_ms: 2000,
        };
        assert_eq!(
            reply_wait(&hold),
            Duration::from_secs(21),
            "held, then settled"
        );
        let swipe = Request::Swipe {
            from: target(),
            to: None,
            delta: Some([0.0, -300.0]),
            rest: true,
            frames_at: vec![0.5],
            observe: Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&swipe), Duration::from_secs(20), "the stop too");
        let tap = Request::Tap {
            target: target(),
            observe: Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&tap), Duration::from_secs(15));
        let pinch = Request::Pinch {
            target: target(),
            scale: 2.0,
            observe: Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&pinch), Duration::from_secs(15));
        let hovers = Request::HoverMany {
            targets: vec![target(); 4],
            max_ms: 1500,
        };
        assert_eq!(
            reply_wait(&hovers),
            Duration::from_secs(20),
            "each hover settles, with a second for its frames"
        );
    }
}
