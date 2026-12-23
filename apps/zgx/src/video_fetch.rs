//! Fork (inline video): fetching a video shown in a chat on another device, for the player
//! (src/video_player.rs) and the system player. The engine serves it in bounded ranges
//! (`ReadChatVideoRange`). The first is small and timed; the rest are sized and overlapped
//! from its speed, so a clip arrives at the link's pace without any one long relay frame.
//!
//! What has arrived is readable at once: a [`Clip`] says which bytes are held, and readers
//! wait for the ones that aren't. A reader waiting further on (a seek, an index at the
//! file's end) moves where the next range is asked from; how much is asked, and how many
//! ranges are in flight, never change for it.

use std::future::Future;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use serde_json::Value as Json;

/// Largest range asked for: the engine's cap per call, one relay frame. The size actually
/// asked and how many are in flight follow the link, as attachment reads do
/// ([`zeron_proto::chunked_read::pace`] from the first range's speed).
pub const RANGE: u64 = zeron_proto::VIDEO_RANGE_MAX_BYTES;
/// Never more than the engine keeps (100 MB).
const MAX_BYTES: u64 = 100 * 1024 * 1024;
/// Half-fetched videos nobody is watching that are kept to go on from.
const KEPT_PARTS: usize = 4;

pub struct Range {
    pub data: Vec<u8>,
    pub size: u64,
}

pub fn decode(reply: &Json, asked: u64) -> Result<Range, String> {
    use base64::Engine as _;
    let offset = reply["offset"].as_u64().unwrap_or(asked);
    if offset != asked {
        return Err(format!("asked for byte {asked}, got {offset}"));
    }
    let size = reply["size"].as_u64().ok_or("The video's size didn't come back.")?;
    let data = base64::engine::general_purpose::STANDARD
        .decode(reply["data"].as_str().unwrap_or_default())
        .map_err(|_| "The video came back garbled.".to_string())?;
    Ok(Range { data, size })
}

fn video_dir() -> Result<PathBuf, String> {
    crate::engine::data_dir()
        .map(|d| d.join("video-cache"))
        .ok_or_else(|| "The video couldn't be kept here.".to_string())
}

fn cache_file_in(dir: &Path, key: &str, path: &str) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| matches!(e.as_str(), "mp4" | "mov" | "webm" | "m4v"))
        .unwrap_or_else(|| "mp4".into());
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    prune(dir);
    Ok(dir.join(format!("v{:016x}.{ext}", hasher.finish())))
}

/// Drops fetched videos not opened for a week, and halves an earlier run left (only the run
/// that wrote one knows which of its bytes are there).
fn prune(dir: &Path) {
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let most = if entry.path().extension().is_some_and(|e| e == "part") { day } else { day * 7 };
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if old.is_some_and(|age| age > most) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Byte ranges held, in order and apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spans(Vec<(u64, u64)>);

impl Spans {
    pub fn add(&mut self, from: u64, to: u64) {
        if to <= from {
            return;
        }
        let (mut from, mut to) = (from, to);
        self.0.retain(|&(a, b)| {
            let apart = b < from || a > to;
            if !apart {
                from = from.min(a);
                to = to.max(b);
            }
            apart
        });
        let at = self.0.partition_point(|&(a, _)| a < from);
        self.0.insert(at, (from, to));
    }

    /// How far the bytes from `at` on are held (`at` itself when it isn't).
    pub fn end_from(&self, at: u64) -> u64 {
        self.0.iter().find(|&&(a, b)| a <= at && at < b).map_or(at, |&(_, b)| b)
    }

    /// The first bytes not held at or after `at`, before `size`.
    fn gap(&self, at: u64, size: u64) -> Option<(u64, u64)> {
        let from = self.end_from(at);
        if from >= size {
            return None;
        }
        let to = self.0.iter().map(|s| s.0).find(|&a| a > from).unwrap_or(size);
        Some((from, to.min(size)))
    }

    pub fn total(&self) -> u64 {
        self.0.iter().map(|&(a, b)| b - a).sum()
    }

    pub fn list(&self) -> &[(u64, u64)] {
        &self.0
    }
}

/// The next range to ask for: the first missing from where someone waits, else the first
/// missing at all. `taken` is what is held or already asked for.
fn next_range(taken: &Spans, wanted: Option<u64>, size: u64, chunk: u64) -> Option<(u64, u64)> {
    let (from, to) = wanted.and_then(|at| taken.gap(at, size)).or_else(|| taken.gap(0, size))?;
    Some((from, chunk.min(to - from)))
}

#[derive(Default)]
struct State {
    size: Option<u64>,
    have: Spans,
    whole: bool,
    error: Option<String>,
    /// A download of it is going on.
    running: bool,
    /// Who needs it: the players showing it, the system player waiting for it.
    users: usize,
    /// Where each reader is, the latest to come last.
    wants: Vec<(u64, u64)>,
}

/// A video on its way here, or here already.
pub struct Clip {
    /// Where it is once whole.
    file: PathBuf,
    /// Where its bytes go until then.
    part: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
}

/// What a reader is told of the bytes from some place on.
#[derive(Debug, PartialEq)]
pub enum Held {
    /// Held up to here.
    To(u64),
    /// Not yet.
    Waiting,
    /// They won't come.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub size: Option<u64>,
    pub have: Spans,
    pub whole: bool,
    pub error: Option<String>,
}

impl Clip {
    fn new(file: PathBuf) -> Self {
        let part = file.with_extension(format!("{:x}.part", std::process::id()));
        Self { file, part, state: Mutex::default(), changed: Condvar::new() }
    }

    /// A video that is a file here already.
    pub fn whole(file: PathBuf, size: u64) -> Self {
        let clip = Self::new(file);
        {
            let mut state = clip.lock();
            state.size = Some(size);
            state.have.add(0, size);
            state.whole = true;
        }
        clip
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        let state = self.lock();
        Status { size: state.size, have: state.have.clone(), whole: state.whole, error: state.error.clone() }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// It open for reading, wherever its bytes are now.
    pub fn open(&self) -> std::io::Result<std::fs::File> {
        // (Locked: the last step of a download moves it.)
        let state = self.lock();
        std::fs::File::open(if state.whole { &self.file } else { &self.part })
    }

    /// Its size, once known: waits up to `most`.
    pub fn size(&self, most: Duration) -> Result<Option<u64>, String> {
        let state = self.lock();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, most, |s| s.size.is_none() && s.error.is_none())
            .unwrap_or_else(|e| e.into_inner());
        match (&state.size, &state.error) {
            (Some(size), _) => Ok(Some(*size)),
            (None, Some(error)) => Err(error.clone()),
            (None, None) => Ok(None),
        }
    }

    /// Whether the bytes at `at` are here, for `reader`, who waits for them up to `most`.
    pub fn wait_at(&self, reader: u64, at: u64, most: Duration) -> Held {
        let mut state = self.lock();
        let held = |s: &State| {
            let end = s.have.end_from(at);
            if end > at {
                Some(Held::To(end))
            } else {
                s.error.clone().map(Held::Failed)
            }
        };
        match state.wants.iter_mut().find(|w| w.0 == reader) {
            Some(want) => want.1 = at,
            None => state.wants.push((reader, at)),
        }
        if let Some(held) = held(&state) {
            return held;
        }
        let (state, _) = self
            .changed
            .wait_timeout_while(state, most, |s| held(s).is_none())
            .unwrap_or_else(|e| e.into_inner());
        held(&state).unwrap_or(Held::Waiting)
    }

    /// `reader` is gone.
    pub fn leave(&self, reader: u64) {
        self.lock().wants.retain(|w| w.0 != reader);
    }

    pub fn join_user(&self) {
        self.lock().users += 1;
    }

    /// One who needed it doesn't any more: with nobody left, its download stops, what has
    /// arrived kept to go on from.
    pub fn drop_user(&self) {
        let mut state = self.lock();
        state.users = state.users.saturating_sub(1);
        drop(state);
        self.changed.notify_all();
    }

    /// Whether a download is to start: it isn't whole and none is going on. One that failed
    /// starts afresh from what it has.
    fn starts(&self) -> bool {
        let mut state = self.lock();
        if state.whole || state.running {
            return false;
        }
        state.running = true;
        state.error = None;
        true
    }

    fn wanted(&self) -> Option<u64> {
        let state = self.lock();
        state.wants.last().map(|w| w.1)
    }

    fn arrived(&self, from: u64, to: u64) {
        self.lock().have.add(from, to);
        self.changed.notify_all();
    }

    fn ended(&self, result: &Result<(), Stop>) {
        let mut state = self.lock();
        state.running = false;
        if let Err(Stop::Failed(why)) = result {
            state.error = Some(why.clone());
        }
        drop(state);
        self.changed.notify_all();
    }
}

#[derive(Debug, PartialEq)]
enum Stop {
    /// Nobody needs it any more.
    Left,
    Failed(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop::Failed(why)
    }
}

impl From<&str> for Stop {
    fn from(why: &str) -> Self {
        Stop::Failed(why.into())
    }
}

thread_local! {
    /// The videos being fetched or half-fetched, by where they go, the latest opened last.
    static CLIPS: std::cell::RefCell<Vec<(PathBuf, Arc<Clip>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The video `path` of `key` (its device, chat and path), whose size is `bytes` if known:
/// here whole from an earlier time, half-fetched, or yet to come.
pub fn clip(key: &str, path: &str, bytes: Option<u64>) -> Result<Arc<Clip>, String> {
    clip_in(&video_dir()?, key, path, bytes)
}

fn clip_in(dir: &Path, key: &str, path: &str, bytes: Option<u64>) -> Result<Arc<Clip>, String> {
    let file = cache_file_in(dir, key, path)?;
    if let Some(size) = bytes
        && file.metadata().is_ok_and(|m| m.is_file() && m.len() == size)
    {
        return Ok(Arc::new(Clip::whole(file, size)));
    }
    CLIPS.with_borrow_mut(|clips| {
        let found = clips.iter().position(|(at, clip)| *at == file && !clip.lock().whole);
        let clip = match found {
            Some(at) => clips.remove(at).1,
            None => Arc::new(Clip::new(file.clone())),
        };
        clips.retain(|(_, clip)| !clip.lock().whole);
        clips.push((file, clip.clone()));
        while clips.len() > KEPT_PARTS {
            let idle = |clip: &Clip| {
                let state = clip.lock();
                state.users == 0 && !state.running
            };
            let last = clips.len() - 1;
            let Some(at) = clips[..last].iter().position(|(_, clip)| idle(clip)) else { break };
            let (_, dropped) = clips.remove(at);
            let _ = std::fs::remove_file(&dropped.part);
        }
        Ok(clip)
    })
}

/// A video yet to come, going to `file`.
#[cfg(test)]
pub(crate) fn clip_for_tests(file: PathBuf) -> Arc<Clip> {
    Arc::new(Clip::new(file))
}

type Pending = Pin<Box<dyn Future<Output = Result<Range, String>>>>;

/// Fetches what `clip` lacks, if nothing does so already, until it is whole or nobody needs
/// it. `fetch(offset, length)` reads one range. (It counts as going on from the call, not
/// from when its future first runs: one who waits for it is not told it stopped.)
pub fn download<F, Fut>(clip: Arc<Clip>, fetch: F) -> impl Future<Output = ()>
where
    F: Fn(u64, u64) -> Fut,
    Fut: Future<Output = Result<Range, String>> + 'static,
{
    /// The download let go of (its window closed) before it ended.
    struct Going(Arc<Clip>);
    impl Drop for Going {
        fn drop(&mut self) {
            let mut state = self.0.lock();
            if state.running {
                state.running = false;
                state.error = Some("The video stopped arriving.".into());
            }
            drop(state);
            self.0.changed.notify_all();
        }
    }
    let going = clip.starts().then(|| Going(clip));
    async move {
        let Some(going) = going else { return };
        let result = fetch_into(&going.0, fetch).await;
        going.0.ended(&result);
    }
}

/// Waits until `clip` is whole, or won't be.
pub async fn finished(clip: &Clip) -> Result<(), String> {
    loop {
        {
            let state = clip.lock();
            if state.whole {
                return Ok(());
            }
            if let Some(why) = &state.error {
                return Err(why.clone());
            }
            if !state.running {
                return Err("The video stopped arriving.".into());
            }
        }
        zgx::timer::sleep(Duration::from_millis(100)).await;
    }
}

async fn fetch_into<F, Fut>(clip: &Arc<Clip>, fetch: F) -> Result<(), Stop>
where
    F: Fn(u64, u64) -> Fut,
    Fut: Future<Output = Result<Range, String>> + 'static,
{
    let held = clip.status();
    let mut out = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(held.have.total() == 0)
        .open(&clip.part)
        .map_err(|e| e.to_string())?;
    let mut keep = |clip: &Clip, at: u64, data: &[u8]| -> Result<(), Stop> {
        out.seek(SeekFrom::Start(at)).and_then(|_| out.write_all(data)).map_err(|e| e.to_string())?;
        clip.arrived(at, at + data.len() as u64);
        Ok(())
    };

    // The first range, small and timed, says how fast the rest may come.
    let known = held.size;
    let first = match known {
        Some(size) => next_range(&held.have, clip.wanted(), size, first_len()),
        None => Some((0, first_len())),
    };
    let mut size = known.unwrap_or_default();
    let mut pace = None;
    if let Some((at, len)) = first {
        let started = std::time::Instant::now();
        let got = fetch(at, len).await?;
        size = known.unwrap_or(got.size);
        checked(&got, at, len, size)?;
        if size > MAX_BYTES {
            return Err("The video is over 100 MB.".into());
        }
        pace = Some(zeron_proto::chunked_read::pace(got.data.len(), started.elapsed()));
        clip.lock().size = Some(size);
        keep(clip, at, &got.data)?;
    }
    let chunk = pace.map_or(RANGE, |p| p.chunk_bytes).clamp(1, RANGE);
    let in_flight = pace.map_or(1, |p| p.in_flight).max(1);

    let mut taken = clip.status().have;
    let mut pending: Vec<(u64, u64, bool, Pending)> = Vec::new();
    loop {
        if clip.lock().users == 0 {
            return Err(Stop::Left);
        }
        while pending.len() < in_flight {
            let Some((at, len)) = next_range(&taken, clip.wanted(), size, chunk) else { break };
            taken.add(at, at + len);
            pending.push((at, len, false, Box::pin(fetch(at, len))));
        }
        if pending.is_empty() {
            break;
        }
        let (done, got) = std::future::poll_fn(|cx| {
            for (i, (_, _, _, fut)) in pending.iter_mut().enumerate() {
                if let Poll::Ready(result) = fut.as_mut().poll(cx) {
                    return Poll::Ready((i, result));
                }
            }
            Poll::Pending
        })
        .await;
        let (at, len, again, _) = pending.remove(done);
        match got {
            Ok(got) => {
                checked(&got, at, len, size)?;
                keep(clip, at, &got.data)?;
            }
            // Once more: the link may have dropped and come back under it.
            Err(_) if !again => pending.push((at, len, true, Box::pin(fetch(at, len)))),
            Err(why) => return Err(why.into()),
        }
    }

    // On the disk before it has its name (off this thread: it can take a while).
    let (tell, told) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let kept = out.sync_all().map_err(|e| e.to_string());
        drop(out);
        let _ = tell.send(kept);
    });
    told.await.map_err(|_| "The video couldn't be kept here.".to_string())??;
    let mut state = clip.lock();
    std::fs::rename(&clip.part, &clip.file).map_err(|e| e.to_string())?;
    state.whole = true;
    Ok(())
}

fn first_len() -> u64 {
    zeron_proto::chunked_read::ATTACHMENT_FIRST_CHUNK_BYTES.min(RANGE)
}

fn checked(got: &Range, at: u64, len: u64, size: u64) -> Result<(), String> {
    if got.size != size {
        return Err("The video changed while it was fetched.".into());
    }
    if got.data.len() as u64 != len.min(size.saturating_sub(at)) {
        return Err("The video arrived short.".into());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    pub(crate) fn block_on<T>(fut: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(fut)
    }

    /// Serves `body` by range, later ranges finishing first, and records what was asked
    /// and the most ranges in flight at once.
    fn serve(
        body: Rc<Vec<u8>>,
        asked: Rc<RefCell<Vec<(u64, u64)>>>,
        live: Rc<RefCell<(usize, usize)>>,
    ) -> impl Fn(u64, u64) -> Pin<Box<dyn Future<Output = Result<Range, String>>>> {
        move |offset, length| {
            let (b, l) = (body.clone(), live.clone());
            asked.borrow_mut().push((offset, length));
            Box::pin(async move {
                {
                    let mut l = l.borrow_mut();
                    l.0 += 1;
                    l.1 = l.1.max(l.0);
                }
                let wait = 30 - (offset / RANGE).min(5) * 5;
                tokio::time::sleep(Duration::from_millis(wait)).await;
                l.borrow_mut().0 -= 1;
                Ok(cut(&b, offset, length))
            })
        }
    }

    pub(crate) fn cut(body: &[u8], offset: u64, length: u64) -> Range {
        let end = (offset + length).min(body.len() as u64) as usize;
        Range { data: body[offset as usize..end].to_vec(), size: body.len() as u64 }
    }

    pub(crate) fn body(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 253) as u8).collect()
    }

    fn fresh(dir: &Path) -> Arc<Clip> {
        let clip = Arc::new(Clip::new(dir.join("v.mp4")));
        clip.join_user();
        clip
    }

    fn left_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_video_arrives_paced_from_its_first_range() {
        use zeron_proto::chunked_read::{ATTACHMENT_FIRST_CHUNK_BYTES, ATTACHMENT_READS_IN_FLIGHT};
        let dir = tempfile::tempdir().unwrap();
        let body = Rc::new(body(RANGE as usize * 5 + 123));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let live = Rc::new(RefCell::new((0usize, 0usize)));
        let clip = fresh(dir.path());
        block_on(download(clip.clone(), serve(body.clone(), asked.clone(), live.clone())));
        assert_eq!(clip.status().error, None);
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body);
        assert_eq!(left_in(dir.path()), ["v.mp4"]);
        let asked = asked.borrow();
        assert_eq!(asked[0], (0, ATTACHMENT_FIRST_CHUNK_BYTES), "a small timed first range");
        // A local "link" is fast: the rest come in full ranges, three at a time.
        assert!(asked[1..asked.len() - 1].iter().all(|&(_, len)| len == RANGE), "{asked:?}");
        assert!(asked.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0), "contiguous: {asked:?}");
        let most = live.borrow().1;
        assert_eq!(most, ATTACHMENT_READS_IN_FLIGHT, "{most} in flight");
    }

    #[test]
    fn a_clip_smaller_than_the_first_range_is_one_read() {
        let dir = tempfile::tempdir().unwrap();
        let body: Rc<Vec<u8>> = Rc::new(vec![7; 1000]);
        let asked = Rc::new(RefCell::new(Vec::new()));
        let clip = fresh(dir.path());
        block_on(download(clip.clone(), serve(body.clone(), asked.clone(), Default::default())));
        assert!(clip.status().whole);
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body);
        assert_eq!(asked.borrow().len(), 1);
    }

    #[test]
    fn a_failed_range_leaves_no_video_and_the_next_try_goes_on_from_what_came() {
        let dir = tempfile::tempdir().unwrap();
        let clip = fresh(dir.path());
        let body = Rc::new(body(RANGE as usize * 3));
        let b = body.clone();
        block_on(download(clip.clone(), move |offset, length| {
            let b = b.clone();
            async move {
                if offset == 0 { Ok(cut(&b, 0, length)) } else { Err("relay went away".to_string()) }
            }
        }));
        let status = clip.status();
        assert!(status.error.as_ref().is_some_and(|e| e.contains("relay went away")), "{status:?}");
        assert!(!status.whole && !clip.file().exists());

        let asked = Rc::new(RefCell::new(Vec::new()));
        block_on(download(clip.clone(), serve(body.clone(), asked.clone(), Default::default())));
        assert!(clip.status().whole && clip.status().error.is_none());
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body);
        assert_eq!(asked.borrow()[0].0, first_len(), "what had come isn't asked for again");
        assert_eq!(left_in(dir.path()), ["v.mp4"]);
    }

    #[test]
    fn a_range_that_fails_once_is_asked_for_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let clip = fresh(dir.path());
        let body = Rc::new(body(RANGE as usize * 3));
        let failed = Rc::new(RefCell::new(0));
        let (b, f) = (body.clone(), failed.clone());
        block_on(download(clip.clone(), move |offset, length| {
            let (b, f) = (b.clone(), f.clone());
            async move {
                if offset > RANGE && *f.borrow() == 0 {
                    *f.borrow_mut() += 1;
                    return Err("the socket closed".to_string());
                }
                Ok(cut(&b, offset, length))
            }
        }));
        assert_eq!(*failed.borrow(), 1);
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body);
    }

    #[test]
    fn a_reader_further_on_is_fetched_for_first_at_the_same_pace() {
        let dir = tempfile::tempdir().unwrap();
        let clip = fresh(dir.path());
        let body = Rc::new(body(RANGE as usize * 12));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let live = Rc::new(RefCell::new((0usize, 0usize)));
        let far = RANGE * 9 + 10;
        // (A reader at `far`, as a seek makes one, there from the start.)
        assert_eq!(clip.wait_at(1, far, Duration::ZERO), Held::Waiting);
        block_on(download(clip.clone(), serve(body.clone(), asked.clone(), live.clone())));
        assert_eq!(asked.borrow()[1], (far, RANGE), "{asked:?}");
        assert_eq!(asked.borrow()[2].0, far + RANGE);
        assert_eq!(live.borrow().1, zeron_proto::chunked_read::ATTACHMENT_READS_IN_FLIGHT);
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body, "and the rest after it");
        assert_eq!(clip.wait_at(1, far, Duration::ZERO), Held::To(body.len() as u64));
    }

    #[test]
    fn a_video_nobody_needs_stops_arriving_and_goes_on_when_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let clip = fresh(dir.path());
        let body = Rc::new(body(RANGE as usize * 8));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (b, a, c) = (body.clone(), asked.clone(), clip.clone());
        block_on(download(clip.clone(), move |offset, length| {
            let (b, a, c) = (b.clone(), a.clone(), c.clone());
            a.borrow_mut().push((offset, length));
            async move {
                if a.borrow().len() > 3 && offset > 0 {
                    c.lock().users = 0;
                }
                Ok(cut(&b, offset, length))
            }
        }));
        let status = clip.status();
        assert!(!status.whole && status.error.is_none(), "left, not failed: {status:?}");
        assert!(status.have.total() > 0 && status.have.total() < body.len() as u64);
        let before = asked.borrow().len();
        assert!(before < 8, "{asked:?}");

        clip.join_user();
        block_on(download(clip.clone(), serve(body.clone(), Default::default(), Default::default())));
        assert_eq!(std::fs::read(clip.file()).unwrap(), *body);
    }

    #[test]
    fn one_download_serves_everyone_opening_the_video_and_few_halves_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let open = |n: usize| clip_in(dir.path(), &format!("far|chat|/x/{n}-video.mp4"), "/x/a-video.mp4", Some(9)).unwrap();
        let first = open(0);
        std::fs::write(&first.part, b"half").unwrap();
        assert!(Arc::ptr_eq(&first, &open(0)));
        assert!(first.starts() && !first.starts(), "a second download doesn't start beside it");
        first.ended(&Err(Stop::Left));
        for n in 1..=KEPT_PARTS {
            open(n);
        }
        assert!(!first.part.exists(), "the oldest half goes");
        assert!(!Arc::ptr_eq(&first, &open(0)));
        // Whole from before: nothing to fetch.
        std::fs::write(first.file(), b"123456789").unwrap();
        assert!(open(0).status().whole);
    }

    #[test]
    fn spans_join_and_say_what_is_missing() {
        let mut s = Spans::default();
        s.add(10, 20);
        s.add(40, 50);
        s.add(0, 5);
        assert_eq!(s.list(), [(0, 5), (10, 20), (40, 50)]);
        assert_eq!((s.end_from(12), s.end_from(20), s.total()), (20, 20, 25));
        assert_eq!(s.gap(0, 60), Some((5, 10)));
        assert_eq!(s.gap(15, 60), Some((20, 40)));
        assert_eq!(s.gap(45, 50), None);
        s.add(5, 10);
        s.add(20, 40);
        assert_eq!(s.list(), [(0, 50)]);
        assert_eq!(next_range(&s, Some(55), 60, 100), Some((55, 5)));
        assert_eq!(next_range(&s, None, 60, 4), Some((50, 4)));
        assert_eq!(next_range(&s, Some(3), 50, 4), None);
    }

    #[test]
    fn the_video_luau_tests_pass() {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let report = zgx_script::test_runner::run(&ui, Some("a shown video"), |outcome| {
            if let Some(failure) = &outcome.failure {
                eprintln!("{}: {failure}", outcome.name);
            }
        })
        .expect("the video tests load");
        assert!(report.outcomes.len() >= 10, "{} found", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{report:?}");
    }

    #[test]
    fn replies_decode_and_names_keep_the_extension() {
        let reply = serde_json::json!({ "data": "AAEC", "offset": 5, "size": 9 });
        let got = decode(&reply, 5).unwrap();
        assert_eq!((got.data, got.size), (vec![0, 1, 2], 9));
        assert!(decode(&reply, 0).is_err());
        let dir = tempfile::tempdir().unwrap();
        let a = cache_file_in(dir.path(), "dev|chat|/x/img_a-video.MOV", "/x/img_a-video.MOV").unwrap();
        let b = cache_file_in(dir.path(), "dev|chat|/x/img_b-video.mp4", "/x/img_b-video.mp4").unwrap();
        assert!(a.to_string_lossy().ends_with(".mov"));
        assert_ne!(a, b);
    }
}
