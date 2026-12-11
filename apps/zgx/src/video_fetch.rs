//! Fork (inline video): fetching a video shown in a chat on another device, for the system
//! player. The engine serves it in bounded ranges (`ReadChatVideoRange`). The first is small
//! and timed; the rest are sized and overlapped from its speed, so a clip arrives at the
//! link's pace without any one long relay frame.

use std::collections::VecDeque;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::Poll;

use serde_json::Value as Json;

/// Largest range asked for: the engine's cap per call, one relay frame. The size actually
/// asked and how many are in flight follow the link, as attachment reads do
/// ([`zeron_proto::chunked_read::pace`] from the first range's speed).
pub const RANGE: u64 = zeron_proto::VIDEO_RANGE_MAX_BYTES;
/// Never more than the engine keeps (100 MB).
const MAX_BYTES: u64 = 100 * 1024 * 1024;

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

/// Where a fetched video is kept: named by a hash of its device, chat and path, with the
/// path's extension so the system player knows it.
pub fn cache_file(key: &str, path: &str) -> Result<PathBuf, String> {
    cache_file_in(&video_dir()?, key, path)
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

/// Drops fetched videos not opened for a week.
fn prune(dir: &Path) {
    let week = std::time::Duration::from_secs(7 * 24 * 60 * 60);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if old.is_some_and(|age| age > week) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

type Pending = Pin<Box<dyn Future<Output = Result<Range, String>>>>;

/// Fetches the whole video into `file` (via a `.part` file beside it). `fetch(offset,
/// length)` reads one range.
pub async fn download<F, Fut>(file: &Path, fetch: F) -> Result<(), String>
where
    F: Fn(u64, u64) -> Fut,
    Fut: Future<Output = Result<Range, String>> + 'static,
{
    let part = file.with_extension("part");
    let done = fetch_into(&part, fetch).await;
    match done {
        Ok(()) => std::fs::rename(&part, file).map_err(|e| e.to_string()),
        Err(err) => {
            let _ = std::fs::remove_file(&part);
            Err(err)
        }
    }
}

async fn fetch_into<F, Fut>(part: &Path, fetch: F) -> Result<(), String>
where
    F: Fn(u64, u64) -> Fut,
    Fut: Future<Output = Result<Range, String>> + 'static,
{
    let started = std::time::Instant::now();
    let first_len = zeron_proto::chunked_read::ATTACHMENT_FIRST_CHUNK_BYTES.min(RANGE);
    let first = fetch(0, first_len).await?;
    let size = first.size;
    if size > MAX_BYTES {
        return Err("The video is over 100 MB.".into());
    }
    if first.data.len() as u64 != first_len.min(size) {
        return Err("The video arrived short.".into());
    }
    let pace = zeron_proto::chunked_read::pace(first.data.len(), started.elapsed());
    let chunk = pace.chunk_bytes.clamp(1, RANGE);
    let in_flight = pace.in_flight.max(1);
    let mut out = std::fs::File::create(part).map_err(|e| e.to_string())?;
    out.write_all(&first.data).map_err(|e| e.to_string())?;
    let mut written = first.data.len() as u64;
    let mut next = written;
    let mut pending: VecDeque<(u64, u64, Pending)> = VecDeque::new();
    while written < size {
        while pending.len() < in_flight && next < size {
            let len = chunk.min(size - next);
            pending.push_back((next, len, Box::pin(fetch(next, len))));
            next += len;
        }
        let (at, len, got) = std::future::poll_fn(|cx| {
            for (_, _, fut) in pending.iter_mut().skip(1) {
                if let Poll::Ready(result) = fut.as_mut().poll(cx) {
                    // Finished early; it is polled again (and returns at once) when its turn comes.
                    *fut = Box::pin(std::future::ready(result));
                }
            }
            let (at, len, fut) = pending.front_mut().expect("a range is in flight");
            fut.as_mut().poll(cx).map(|r| (*at, *len, r))
        })
        .await;
        pending.pop_front();
        let got = got?;
        if at != written || got.data.is_empty() {
            return Err("The video stopped arriving.".into());
        }
        if got.size != size {
            return Err("The video changed while it was fetched.".into());
        }
        if got.data.len() as u64 != len {
            return Err("The video arrived short.".into());
        }
        out.write_all(&got.data).map_err(|e| e.to_string())?;
        written += len;
    }
    out.sync_all().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn block_on<T>(fut: impl Future<Output = T>) -> T {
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
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                l.borrow_mut().0 -= 1;
                let end = (offset + length).min(b.len() as u64) as usize;
                Ok(Range { data: b[offset as usize..end].to_vec(), size: b.len() as u64 })
            })
        }
    }

    #[test]
    fn a_video_arrives_paced_from_its_first_range() {
        use zeron_proto::chunked_read::{ATTACHMENT_FIRST_CHUNK_BYTES, ATTACHMENT_READS_IN_FLIGHT};
        let dir = tempfile::tempdir().unwrap();
        let body: Rc<Vec<u8>> = Rc::new((0..(RANGE as usize * 5 + 123)).map(|i| (i % 253) as u8).collect());
        let asked = Rc::new(RefCell::new(Vec::new()));
        let live = Rc::new(RefCell::new((0usize, 0usize)));
        let file = dir.path().join("v.mp4");
        block_on(download(&file, serve(body.clone(), asked.clone(), live.clone()))).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), *body);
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
        let file = dir.path().join("v.mp4");
        block_on(download(&file, serve(body.clone(), asked.clone(), Default::default()))).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), *body);
        assert_eq!(asked.borrow().len(), 1);
    }

    #[test]
    fn a_failed_range_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("v.mp4");
        let err = block_on(download(&file, |offset, length| async move {
            if offset == 0 {
                Ok(Range { data: vec![0; length as usize], size: RANGE * 3 })
            } else {
                Err("relay went away".to_string())
            }
        }))
        .unwrap_err();
        assert!(err.contains("relay went away"));
        assert!(!file.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "the temporary is gone too");
    }

    #[test]
    fn the_video_line_luau_tests_pass() {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let report = zgx_script::test_runner::run(&ui, Some("a shown video"), |outcome| {
            if let Some(failure) = &outcome.failure {
                eprintln!("{}: {failure}", outcome.name);
            }
        })
        .expect("video line tests load");
        assert_eq!(report.outcomes.len(), 2);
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
