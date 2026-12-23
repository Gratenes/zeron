//! Fork (inline video): what the in-app player's web view loads. A small server on this
//! machine's loopback alone answers for three things: the player's page
//! (video_player.html), each video being shown, and how much of it has arrived.
//!
//! It serves no folder and takes no path. A video is known by a random name made when it is
//! opened and forgotten when its viewer closes; the page by another. A request must name the
//! server's own address as its host (no other site's name can stand for it), and another
//! site's page asking is refused. The page runs its own script alone (its policy names it),
//! and gets a video's name and the app's words as text.
//!
//! A video still arriving plays as it does: a range not here yet is answered when it is, and
//! its place is fetched next (src/video_fetch.rs).

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crate::video_fetch::{Clip, Held};

const PAGE: &str = include_str!("video_player.html");
/// The app's own face, for the page's words.
const FACE: &[u8] = include_bytes!("../fonts/Geist.ttf");
/// Connections answered at once: a player has a few (its page, its video's ranges, how it is
/// coming along).
const CONNECTIONS: usize = 32;
const HEAD_BYTES: usize = 16 * 1024;
/// How long a wait for bytes goes before it looks whether anyone still wants them.
const LOOK: Duration = Duration::from_millis(250);

/// What the page is told to open.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The player's page.
    pub page: String,
    /// The video's name here, to close it by.
    pub token: String,
    /// The video, and how it is coming along, on the page's own origin.
    pub src: String,
    pub status: String,
}

struct Ticket {
    clip: Arc<Clip>,
    mime: &'static str,
    open: AtomicBool,
    /// Its connections, shut as it closes: one may be waiting on a player that stopped
    /// reading.
    streams: Mutex<HashMap<u64, TcpStream>>,
}

impl Ticket {
    fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

pub struct Server {
    host: String,
    page: String,
    tickets: Mutex<HashMap<String, Arc<Ticket>>>,
    connections: AtomicUsize,
    serial: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A name nobody can guess.
fn random_name() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The kind of video a file's name says it is. (A `.mov` of the kinds a page plays is an
/// MP4 but for its name, and one called QuickTime isn't tried.)
fn mime_of(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        _ => None,
    }
}

/// The app's server, started the first time a video plays.
fn server() -> Result<Arc<Server>, String> {
    static SERVER: OnceLock<Mutex<Option<Arc<Server>>>> = OnceLock::new();
    let mut kept = lock(SERVER.get_or_init(Mutex::default));
    if let Some(server) = &*kept {
        return Ok(server.clone());
    }
    let server = Server::start()?;
    *kept = Some(server.clone());
    Ok(server)
}

pub fn open(clip: Arc<Clip>) -> Result<Opened, String> {
    let opened = server()?.open(clip)?;
    autoplay::allow();
    Ok(opened)
}

pub fn close(token: &str) {
    if let Ok(server) = server() {
        server.close(token);
    }
}

impl Server {
    pub fn start() -> Result<Arc<Self>, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let server = Arc::new(Self {
            host: format!("127.0.0.1:{port}"),
            page: random_name()?,
            tickets: Mutex::default(),
            connections: AtomicUsize::new(0),
            serial: AtomicU64::new(0),
        });
        let serving = server.clone();
        std::thread::Builder::new()
            .name("video-player".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    match stream {
                        Ok(stream) => serving.clone().take(stream),
                        // (Out of handles, say: not a loop that spins on it.)
                        Err(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(server)
    }

    pub fn open(&self, clip: Arc<Clip>) -> Result<Opened, String> {
        let mime = mime_of(clip.file()).ok_or("Not a video this can play.")?;
        let token = random_name()?;
        clip.join_user();
        let ticket = Ticket { clip, mime, open: AtomicBool::new(true), streams: Mutex::default() };
        lock(&self.tickets).insert(token.clone(), Arc::new(ticket));
        Ok(Opened {
            page: format!("http://{}/{}/", self.host, self.page),
            src: format!("/v/{token}"),
            status: format!("/s/{token}"),
            token,
        })
    }

    pub fn close(&self, token: &str) {
        let Some(ticket) = lock(&self.tickets).remove(token) else { return };
        ticket.open.store(false, Ordering::Release);
        for (_, stream) in lock(&ticket.streams).drain() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        ticket.clip.drop_user();
    }

    fn take(self: Arc<Self>, stream: TcpStream) {
        if self.connections.fetch_add(1, Ordering::AcqRel) >= CONNECTIONS {
            self.connections.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        struct Taken(Arc<Server>);
        impl Drop for Taken {
            fn drop(&mut self) {
                self.0.connections.fetch_sub(1, Ordering::AcqRel);
            }
        }
        let taken = Taken(self);
        let _ = std::thread::Builder::new().name("video-player".into()).spawn(move || {
            let _ = taken.0.answer(stream);
        });
    }

    fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Some(request) = Request::read(&mut stream)? else {
            return reply(&mut stream, 400, &[], b"");
        };
        if !matches!(request.method.as_str(), "GET" | "HEAD") {
            return reply(&mut stream, 405, &[], b"");
        }
        // Reached by another name (a site's, pointed here), or asked by another site's page.
        let foreign = request.header("host") != Some(self.host.as_str())
            || request.header("sec-fetch-site").is_some_and(|s| !matches!(s, "same-origin" | "none"))
            || request.header("origin").is_some_and(|o| o.strip_prefix("http://") != Some(self.host.as_str()));
        if foreign {
            return reply(&mut stream, 403, &[], b"");
        }
        let mut parts = request.path.trim_start_matches('/').splitn(2, '/');
        match (parts.next().unwrap_or_default(), parts.next()) {
            (name, Some("")) if name == self.page => self.page(&mut stream),
            (name, Some("geist.ttf")) if name == self.page => reply(&mut stream, 200, &[("Content-Type", "font/ttf")], FACE),
            (kind @ ("v" | "s"), Some(token)) => {
                let Some(ticket) = lock(&self.tickets).get(token).cloned() else {
                    return reply(&mut stream, 404, &[], b"");
                };
                if kind == "s" {
                    return reply(&mut stream, 200, &[("Content-Type", "application/json")], status(&ticket).as_bytes());
                }
                let id = self.serial.fetch_add(1, Ordering::Relaxed);
                lock(&ticket.streams).insert(id, stream.try_clone()?);
                let sent = if ticket.is_open() { video(&mut stream, &request, &ticket, id) } else { Ok(()) };
                ticket.clip.leave(id);
                lock(&ticket.streams).remove(&id);
                sent
            }
            _ => reply(&mut stream, 404, &[], b""),
        }
    }

    fn page(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        // (Asked for: the web view's browser is up, with what it was to be started with.)
        autoplay::done();
        let nonce = random_name().map_err(std::io::Error::other)?;
        let policy = format!(
            "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; media-src 'self'; \
             font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let page = PAGE.replace("{{nonce}}", &nonce);
        let headers = [("Content-Type", "text/html; charset=utf-8"), ("Content-Security-Policy", policy.as_str())];
        reply(stream, 200, &headers, page.as_bytes())
    }
}

/// How `ticket`'s video is coming along, as JSON.
fn status(ticket: &Ticket) -> String {
    let status = ticket.clip.status();
    serde_json::json!({
        "size": status.size,
        "have": status.have.total(),
        "spans": status.have.list(),
        "whole": status.whole,
        "error": status.error,
    })
    .to_string()
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn read(stream: &mut TcpStream) -> std::io::Result<Option<Self>> {
        let mut head = Vec::new();
        let mut buf = [0u8; 2048];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf)?;
            if n == 0 || head.len() + n > HEAD_BYTES {
                return Ok(None);
            }
            head.extend_from_slice(&buf[..n]);
        }
        Ok(Self::parse(&String::from_utf8_lossy(&head)))
    }

    fn parse(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
        first.next().filter(|v| v.starts_with("HTTP/1."))?;
        let headers = lines
            .take_while(|l| !l.is_empty())
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
            .collect();
        Some(Self { method, path, headers })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        _ => "Service Unavailable",
    }
}

fn head(status: u16, length: u64, headers: &[(&str, &str)]) -> String {
    let mut out = format!(
        "HTTP/1.1 {status} {}\r\nContent-Length: {length}\r\nConnection: close\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n",
        reason(status)
    );
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    out
}

fn reply(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &[u8]) -> std::io::Result<()> {
    stream.write_all(head(status, body.len() as u64, headers).as_bytes())?;
    stream.write_all(body)
}

/// The bytes a `Range` header asks of `size`: first and one past the last. None when it asks
/// for all; an error when for none there are.
fn asked_range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(range) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return Ok(None) };
    // (Several at once: answered whole, as a server may.)
    if range.contains(',') {
        return Ok(None);
    }
    let Some((from, to)) = range.split_once('-') else { return Ok(None) };
    let (from, to) = (from.trim(), to.trim());
    let span = match (from.parse::<u64>().ok(), to.parse::<u64>().ok()) {
        (Some(from), Some(last)) => (from, last.saturating_add(1).min(size)),
        (Some(from), None) if to.is_empty() => (from, size),
        (None, Some(last)) if from.is_empty() => (size.saturating_sub(last), size),
        _ => return Ok(None),
    };
    if span.0 >= span.1 { Err(()) } else { Ok(Some(span)) }
}

/// Whether the other end has gone.
fn hung_up(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let gone = match stream.peek(&mut [0u8; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    stream.set_nonblocking(false).is_err() || gone
}

fn video(stream: &mut TcpStream, request: &Request, ticket: &Ticket, reader: u64) -> std::io::Result<()> {
    let size = loop {
        match ticket.clip.size(LOOK) {
            Ok(Some(size)) => break size,
            Ok(None) if ticket.is_open() && !hung_up(stream) => {}
            Ok(None) => return Ok(()),
            // (Why is in its status.)
            Err(_) => return reply(stream, 503, &[], b""),
        }
    };
    let Ok(range) = asked_range(request.header("range"), size) else {
        return reply(stream, 416, &[("Content-Range", &format!("bytes */{size}"))], b"");
    };
    let (from, to) = range.unwrap_or((0, size));
    let spans = format!("bytes {from}-{}/{size}", to.saturating_sub(1));
    let mut headers = vec![("Content-Type", ticket.mime), ("Accept-Ranges", "bytes")];
    if range.is_some() {
        headers.push(("Content-Range", &spans));
    }
    let status = if range.is_some() { 206 } else { 200 };
    stream.write_all(head(status, to - from, &headers).as_bytes())?;
    if request.method == "HEAD" {
        return Ok(());
    }
    let mut file: Option<std::fs::File> = None;
    let mut buf = vec![0u8; 64 * 1024];
    let mut at = from;
    while at < to {
        let end = match ticket.clip.wait_at(reader, at, LOOK) {
            Held::To(end) => end.min(to),
            Held::Waiting if ticket.is_open() && !hung_up(stream) => continue,
            // (Cut short: the page asks its status why.)
            Held::Waiting | Held::Failed(_) => return Ok(()),
        };
        // (Opened once something is there to read.)
        let file = match &mut file {
            Some(file) => file,
            None => file.insert(ticket.clip.open()?),
        };
        file.seek(SeekFrom::Start(at))?;
        while at < end {
            let most = buf.len().min((end - at) as usize);
            let n = file.read(&mut buf[..most])?;
            if n == 0 {
                return Ok(());
            }
            stream.write_all(&buf[..n])?;
            at += n as u64;
        }
    }
    Ok(())
}

/// Letting the player start with its sound on. A page plays with sound only once it was
/// clicked; the click that opens a video is on the app, not in the page. WebView2 takes the
/// browser's switch for that from the environment as it starts a browser, and the player has
/// a browser of its own (its web view names a scheme no other does: ui/ds/video_player.luau),
/// so the switch is there from a video's opening until its page is asked for, and a page in
/// the browser panel never gets it. Without it (a runtime that drops the switch) the player
/// shows its play button instead.
mod autoplay {
    #[cfg(windows)]
    const NAME: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
    #[cfg(windows)]
    const SWITCH: &str = "--autoplay-policy=no-user-gesture-required";

    #[cfg(windows)]
    pub fn allow() {
        if std::env::var_os(NAME).is_none() {
            // SAFETY: always sound on Windows, whose environment calls are synchronized.
            unsafe { std::env::set_var(NAME, SWITCH) };
        }
    }

    #[cfg(windows)]
    pub fn done() {
        if std::env::var_os(NAME).is_some_and(|v| v == SWITCH) {
            // SAFETY: as above.
            unsafe { std::env::remove_var(NAME) };
        }
    }

    #[cfg(not(windows))]
    pub fn allow() {}

    #[cfg(not(windows))]
    pub fn done() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_fetch::tests::{block_on, body, cut};
    use crate::video_fetch::{RANGE, clip_for_tests, download};

    fn ask_as(host: &str, path: &str, extra: &str) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(host).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream.write_all(format!("GET {path} HTTP/1.1\r\n{extra}\r\n").as_bytes()).unwrap();
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all);
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").map_or(all.len(), |at| at + 4);
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, head, all[end..].to_vec())
    }

    fn ask(server: &Server, path: &str, extra: &str) -> (u16, String, Vec<u8>) {
        ask_as(&server.host, path, &format!("Host: {}\r\n{extra}", server.host))
    }

    fn whole(dir: &std::path::Path, name: &str, body: &[u8]) -> Arc<Clip> {
        let file = dir.join(name);
        std::fs::write(&file, body).unwrap();
        Arc::new(Clip::whole(file, body.len() as u64))
    }

    #[test]
    fn a_video_is_served_whole_and_by_range_under_its_own_name_alone() {
        let dir = tempfile::tempdir().unwrap();
        let body = body(200_000);
        let server = Server::start().unwrap();
        let opened = server.open(whole(dir.path(), "a-video.mp4", &body)).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "no").unwrap();

        let (status, head, got) = ask(&server, &opened.src, "");
        assert_eq!((status, got.len()), (200, body.len()));
        assert!(head.contains("Content-Type: video/mp4\r\n") && head.contains("Accept-Ranges: bytes\r\n"), "{head}");
        assert!(!head.to_ascii_lowercase().contains("access-control"), "no other origin may read it: {head}");
        let (status, head, got) = ask(&server, &opened.src, "Range: bytes=100-199\r\n");
        assert_eq!((status, got.as_slice()), (206, &body[100..200]));
        assert!(head.contains("Content-Range: bytes 100-199/200000\r\n"), "{head}");
        assert_eq!(ask(&server, &opened.src, "Range: bytes=199990-\r\n").2, &body[199_990..]);
        assert_eq!(ask(&server, &opened.src, "Range: bytes=-5\r\n").2, &body[199_995..]);
        assert_eq!(ask(&server, &opened.src, "Range: bytes=200000-\r\n").0, 416);

        for path in [
            "/".to_owned(),
            "/v/".into(),
            "/v/0000".into(),
            format!("{}/", opened.src),
            format!("{}/../secret.txt", opened.src),
            "/v/../../secret.txt".into(),
            dir.path().join("secret.txt").to_string_lossy().into_owned(),
            format!("/v/{}", dir.path().join("a-video.mp4").display()),
        ] {
            let (status, _, got) = ask(&server, &path, "");
            assert_eq!((status, got.len()), (404, 0), "{path}");
        }
    }

    #[test]
    fn only_the_players_own_page_may_ask() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let opened = server.open(whole(dir.path(), "a.webm", b"video")).unwrap();
        let ours = format!("Host: {}\r\n", server.host);
        let port = server.host.rsplit(':').next().unwrap();
        assert_eq!(ask_as(&server.host, &opened.src, &ours).0, 200);
        assert_eq!(ask_as(&server.host, &opened.src, &format!("{ours}Sec-Fetch-Site: same-origin\r\n")).0, 200);
        for extra in [
            String::new(),
            format!("Host: rebound.example:{port}\r\n"),
            format!("Host: localhost:{port}\r\n"),
            format!("{ours}Origin: https://site.example\r\n"),
            format!("{ours}Sec-Fetch-Site: cross-site\r\n"),
        ] {
            let (status, _, got) = ask_as(&server.host, &opened.src, &extra);
            assert_eq!((status, got.len()), (403, 0), "{extra:?}");
        }
    }

    #[test]
    fn the_page_runs_its_own_script_alone() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let opened = server.open(whole(dir.path(), "a.mp4", b"video")).unwrap();
        let path = opened.page.strip_prefix(&format!("http://{}", server.host)).unwrap();
        let (status, head, page) = ask(&server, path, "");
        let page = String::from_utf8(page).unwrap();
        assert_eq!(status, 200);
        let nonce = head.split("script-src 'nonce-").nth(1).and_then(|s| s.split('\'').next()).unwrap();
        assert!(head.contains("default-src 'none'"), "{head}");
        assert!(!head.contains("unsafe"), "{head}");
        assert!(page.contains(&format!("<script nonce=\"{nonce}\">")) && !page.contains("{{nonce}}"));
        assert!(!page.contains("innerHTML"), "names and words go in as text");
        assert!(!page.contains(&opened.token), "a page asked for on its own names no video");
        assert_ne!(ask(&server, path, "").1, head, "a new nonce each time");
    }

    #[test]
    fn closing_a_video_ends_its_streams_and_forgets_it() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let clip = clip_for_tests(dir.path().join("a.mp4"));
        let opened = server.open(clip.clone()).unwrap();
        // One waiting for a video that never comes.
        let (host, src) = (server.host.clone(), opened.src.clone());
        let waiting = std::thread::spawn(move || ask_as(&host, &src, &format!("Host: {host}\r\n")));
        std::thread::sleep(Duration::from_millis(100));
        server.close(&opened.token);
        let (_, _, got) = waiting.join().unwrap();
        assert!(got.is_empty());
        assert_eq!(ask(&server, &opened.src, "").0, 404);
        assert_eq!(ask(&server, &opened.status, "").0, 404);
        assert!(server.open(whole(dir.path(), "a.txt", b"words")).is_err(), "a video alone");
    }

    #[test]
    fn a_video_plays_while_it_arrives() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let clip = clip_for_tests(dir.path().join("a.mp4"));
        let opened = server.open(clip.clone()).unwrap();
        let body = Arc::new(body(RANGE as usize * 6 + 7));
        let (b, size) = (body.clone(), body.len());
        let fetching = std::thread::spawn(move || {
            block_on(download(clip, move |offset, length| {
                let b = b.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    Ok(cut(&b, offset, length))
                }
            }))
        });
        let tail = format!("Range: bytes={}-\r\n", size - 100);
        let (host, src) = (server.host.clone(), opened.src.clone());
        let all = std::thread::spawn(move || ask_as(&host, &src, &format!("Host: {host}\r\nRange: bytes=0-\r\n")));
        let (status, head, got) = ask(&server, &opened.src, &tail);
        assert_eq!((status, got.as_slice()), (206, &body[size - 100..]), "{head}");
        let (status, _, got) = all.join().unwrap();
        assert_eq!((status, got == *body), (206, true));
        fetching.join().unwrap();
        let said: serde_json::Value = serde_json::from_slice(&ask(&server, &opened.status, "").2).unwrap();
        assert_eq!((said["whole"].as_bool(), said["have"].as_u64()), (Some(true), Some(size as u64)));
    }

    #[test]
    fn a_video_that_cannot_come_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let clip = clip_for_tests(dir.path().join("a.mp4"));
        let opened = server.open(clip.clone()).unwrap();
        block_on(download(clip, |_, _| async { Err("the video is gone".to_string()) }));
        assert_eq!(ask(&server, &opened.src, "").0, 503);
        let said: serde_json::Value = serde_json::from_slice(&ask(&server, &opened.status, "").2).unwrap();
        assert_eq!(said["error"].as_str(), Some("the video is gone"));
    }

    #[test]
    fn ranges_are_read_as_a_browser_writes_them() {
        assert_eq!(asked_range(None, 10), Ok(None));
        assert_eq!(asked_range(Some("bytes=0-"), 10), Ok(Some((0, 10))));
        assert_eq!(asked_range(Some("bytes=2-3"), 10), Ok(Some((2, 4))));
        assert_eq!(asked_range(Some("bytes=2-99"), 10), Ok(Some((2, 10))));
        assert_eq!(asked_range(Some("bytes=-3"), 10), Ok(Some((7, 10))));
        assert_eq!(asked_range(Some("bytes=10-"), 10), Err(()));
        assert_eq!(asked_range(Some("bytes=5-2"), 10), Err(()));
        assert_eq!(asked_range(Some("bytes=0-1,4-5"), 10), Ok(None));
        assert_eq!(asked_range(Some("pages=1"), 10), Ok(None));
    }

    /// Not a test: the player, for a browser to look at. Serves `ZERON_PLAYER_CLIPS` (paths,
    /// by commas; `slow:` before one brings it at 400 KB/s, `gone:` never) as remote videos
    /// come, writes what was opened to `ZERON_PLAYER_OUT`, and ends when that file goes.
    #[test]
    #[ignore = "serves the player for a browser"]
    fn serve_the_player() {
        let clips = std::env::var("ZERON_PLAYER_CLIPS").expect("clips");
        let out = std::path::PathBuf::from(std::env::var("ZERON_PLAYER_OUT").expect("out"));
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().unwrap();
        let mut said = Vec::new();
        for (n, clip) in clips.split(',').enumerate() {
            let (kind, path) = match clip.split_once(':') {
                Some((kind @ ("slow" | "gone"), path)) => (kind, path),
                _ => ("", clip),
            };
            let bytes = std::fs::read(path).unwrap();
            let opened = if kind.is_empty() {
                server.open(Arc::new(Clip::whole(path.into(), bytes.len() as u64))).unwrap()
            } else {
                let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy().into_owned();
                let clip = clip_for_tests(dir.path().join(format!("{n}-{name}")));
                let opened = server.open(clip.clone()).unwrap();
                let gone = kind == "gone";
                std::thread::spawn(move || {
                    block_on(download(clip, move |offset, length| {
                        let range = cut(&bytes, offset, length);
                        async move {
                            tokio::time::sleep(Duration::from_millis(range.data.len() as u64 / 400)).await;
                            if gone { Err("the video is gone".to_string()) } else { Ok(range) }
                        }
                    }))
                });
                opened
            };
            said.push(serde_json::json!({
                "name": path, "page": opened.page, "src": opened.src, "status": opened.status, "token": opened.token,
            }));
        }
        std::fs::write(&out, serde_json::to_vec(&said).unwrap()).unwrap();
        while out.exists() {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}
