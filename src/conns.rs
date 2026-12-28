//! The HTTP listener of the web and the NMOS port: idle connections must not take
//! `/livez` away by using up the file descriptors.
//!
//! A new connection has [`HEADER_TIMEOUT`] for its first request. At [`MAX`]
//! connections the one that waits longest for a request makes room for a new one.
//! A WebSocket and a request in work are never closed here.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::os::fd::{AsRawFd, RawFd};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};

/// Most connections of one port (two ports, and usually 1024 file descriptors).
pub const MAX: usize = 256;
/// Time for the first complete request header of a connection.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// A request without a byte in or out for this long counts as given up.
const REQUEST_IDLE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// No request header yet.
    New,
    /// A request is read or answered.
    Request,
    /// Answered (or still being written), the next request may come.
    Idle,
    /// A WebSocket.
    Upgraded,
    /// Shut down here, not dropped by the server yet.
    Closing,
}

struct Entry {
    fd: RawFd,
    phase: Phase,
    since: Instant,
}

#[derive(Default)]
struct Table {
    next: u64,
    entries: HashMap<u64, Entry>,
}

impl Table {
    /// Shut a connection down; the server reads its end and drops it. The entry goes
    /// before the socket is closed ([`Conn`]'s drop), so `fd` is still this socket.
    fn close(&mut self, id: u64) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.phase = Phase::Closing;
            // SAFETY: plain system call on an open descriptor.
            unsafe { libc::shutdown(e.fd, libc::SHUT_RDWR) };
        }
    }

    fn close_silent(&mut self, timeout: Duration) {
        let late: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, e)| e.phase == Phase::New && e.since.elapsed() >= timeout)
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            self.close(id);
        }
    }

    /// Whether there is room for one more, after closing the longest waiting one.
    fn make_room(&mut self, max: usize) -> bool {
        let open = self.entries.values().filter(|e| e.phase != Phase::Closing);
        if open.count() < max {
            return true;
        }
        let longest = self
            .entries
            .iter()
            .filter(|(_, e)| match e.phase {
                Phase::New | Phase::Idle => true,
                Phase::Request => e.since.elapsed() >= REQUEST_IDLE,
                Phase::Upgraded | Phase::Closing => false,
            })
            .min_by_key(|(_, e)| e.since)
            .map(|(id, _)| *id);
        longest.inspect(|id| self.close(*id)).is_some()
    }
}

type Shared = Arc<Mutex<Table>>;

fn lock(table: &Shared) -> MutexGuard<'_, Table> {
    table.lock().unwrap_or_else(|e| e.into_inner())
}

/// A TCP listener for `axum::serve` with the limits of this module.
pub struct Listener {
    tcp: TcpListener,
    table: Shared,
    max: usize,
    header_timeout: Duration,
    tick: tokio::time::Interval,
    warned: Option<Instant>,
}

impl Listener {
    pub fn new(tcp: TcpListener) -> Self {
        Self::with_limits(tcp, MAX, HEADER_TIMEOUT)
    }

    fn with_limits(tcp: TcpListener, max: usize, header_timeout: Duration) -> Self {
        Self {
            tcp,
            table: Shared::default(),
            max,
            header_timeout,
            tick: tokio::time::interval(header_timeout / 10),
            warned: None,
        }
    }
}

impl axum::serve::Listener for Listener {
    type Io = Conn;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Conn, SocketAddr) {
        loop {
            let (stream, addr) = tokio::select! {
                accepted = axum::serve::Listener::accept(&mut self.tcp) => accepted,
                _ = self.tick.tick() => {
                    lock(&self.table).close_silent(self.header_timeout);
                    continue;
                }
            };
            let mut table = lock(&self.table);
            if !table.make_room(self.max) {
                if self.warned.is_none_or(|t| t.elapsed().as_secs() >= 60) {
                    self.warned = Some(Instant::now());
                    tracing::warn!(
                        "{} connections in use: a new one from {addr} is refused",
                        self.max
                    );
                }
                continue;
            }
            let id = table.next;
            table.next += 1;
            table.entries.insert(
                id,
                Entry {
                    fd: stream.as_raw_fd(),
                    phase: Phase::New,
                    since: Instant::now(),
                },
            );
            let conn = Conn {
                stream,
                table: self.table.clone(),
                id,
                phase: Phase::New,
                started: false,
                newlines: 0,
            };
            return (conn, addr);
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}

/// The address of the client of a request (`ConnectInfo`).
#[derive(Clone, Copy)]
pub struct Client(pub SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, Listener>> for Client {
    fn connect_info(stream: axum::serve::IncomingStream<'_, Listener>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// An accepted connection, which keeps its phase in the listener's table.
pub struct Conn {
    stream: TcpStream,
    table: Shared,
    id: u64,
    phase: Phase,
    /// The end of the request header: an empty line after the first text.
    started: bool,
    newlines: u8,
}

impl Conn {
    fn set(&mut self, phase: Phase) {
        self.phase = phase;
        if let Some(e) = lock(&self.table).entries.get_mut(&self.id) {
            if e.phase != Phase::Closing {
                e.phase = phase;
                e.since = Instant::now();
            }
        }
    }

    fn on_read(&mut self, bytes: &[u8]) {
        match self.phase {
            Phase::New | Phase::Idle => {
                for b in bytes {
                    match b {
                        b'\r' => {}
                        b'\n' => self.newlines += u8::from(self.started),
                        _ => {
                            self.started = true;
                            self.newlines = 0;
                        }
                    }
                    if self.newlines == 2 {
                        self.set(Phase::Request);
                        break;
                    }
                }
            }
            Phase::Request => self.set(Phase::Request),
            Phase::Upgraded | Phase::Closing => {}
        }
    }

    fn on_write(&mut self, bytes: &[u8]) {
        match self.phase {
            // 100 Continue: the request's body follows.
            Phase::Request if bytes.starts_with(b"HTTP/1.1 100") => {}
            Phase::Request if bytes.starts_with(b"HTTP/1.1 101") => self.set(Phase::Upgraded),
            Phase::Request => {
                self.started = false;
                self.newlines = 0;
                self.set(Phase::Idle);
            }
            Phase::New | Phase::Idle => self.set(Phase::Idle),
            Phase::Upgraded | Phase::Closing => {}
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        lock(&self.table).entries.remove(&self.id);
    }
}

impl AsyncRead for Conn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.on_read(&buf.filled()[before..]);
        }
        result
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(_)) = result {
            self.on_write(buf);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::ws::{Message, WebSocketUpgrade};
    use axum::routing::{get, post};
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server with a limit of 4: `/livez`, `/ws` (echo), `/slow` (0.8 s), `/body`.
    async fn server(header_timeout: Duration) -> SocketAddr {
        let app = axum::Router::new()
            .route("/livez", get(|| async { "ok" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    "slow"
                }),
            )
            .route("/body", post(|b: String| async move { b }))
            .route(
                "/ws",
                get(|ws: WebSocketUpgrade| async {
                    ws.on_upgrade(|mut s| async move {
                        while let Some(Ok(Message::Text(t))) = s.recv().await {
                            let _ = s.send(Message::Text(t)).await;
                        }
                    })
                }),
            );
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let listener = Listener::with_limits(tcp, 4, header_timeout);
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    async fn request(addr: SocketAddr, text: &str) -> TcpStream {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(text.as_bytes()).await.unwrap();
        s
    }

    async fn answer(s: &mut TcpStream) -> String {
        let mut text = String::new();
        let read = s.read_to_string(&mut text);
        let _ = tokio::time::timeout(Duration::from_secs(3), read).await;
        text
    }

    const LIVEZ: &str = "GET /livez HTTP/1.1\r\nhost: a\r\nconnection: close\r\n\r\n";

    #[tokio::test]
    async fn idle_connections_make_room_and_used_ones_stay() {
        let addr = server(Duration::from_secs(60)).await;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
            .await
            .unwrap();
        let mut slow = request(
            addr,
            "GET /slow HTTP/1.1\r\nhost: a\r\nconnection: close\r\n\r\n",
        )
        .await;
        let mut idle = Vec::new();
        for _ in 0..40 {
            // Nothing, a part of a header, or empty lines only.
            for text in ["", "GET / HTTP/1.1\r\nhost:", "\r\n\r\n\r\n"] {
                idle.push(request(addr, text).await);
            }
        }
        assert!(answer(&mut request(addr, LIVEZ).await)
            .await
            .ends_with("ok"));
        assert!(answer(&mut slow).await.ends_with("slow"));
        ws.send("still here".into()).await.unwrap();
        let echo = ws.next().await.unwrap().unwrap();
        assert_eq!(echo.into_text().unwrap().as_str(), "still here");
    }

    #[tokio::test]
    async fn only_a_connection_without_a_request_times_out() {
        let addr = server(Duration::from_millis(300)).await;
        let mut silent = request(addr, "GET /livez HTTP/1.1\r\n").await;
        let mut slow = request(
            addr,
            "GET /slow HTTP/1.1\r\nhost: a\r\nconnection: close\r\n\r\n",
        )
        .await;
        // A body that comes later than the time-out, then the connection is used again.
        let mut body = request(
            addr,
            "POST /body HTTP/1.1\r\nhost: a\r\ncontent-length: 5\r\n\r\n",
        )
        .await;
        let start = Instant::now();
        assert_eq!(silent.read(&mut [0; 8]).await.unwrap_or(0), 0);
        assert!(start.elapsed() < Duration::from_millis(700));
        body.write_all(b"hello").await.unwrap();
        let mut buf = [0; 512];
        let n = body.read(&mut buf).await.unwrap();
        assert!(buf[..n].ends_with(b"hello"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        body.write_all(LIVEZ.as_bytes()).await.unwrap();
        assert!(answer(&mut body).await.ends_with("ok"));
        assert!(answer(&mut slow).await.ends_with("slow"));
    }
}
