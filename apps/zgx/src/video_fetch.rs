//! Fork (inline video): fetching a video shown in a chat on another device, for the system
//! player. The engine serves it in bounded ranges (`ReadChatVideoRange`); a few are kept in
//! flight so a clip arrives at the link's speed without any one large relay frame.

use std::collections::VecDeque;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::Poll;

use serde_json::Value as Json;

/// Bytes per range: the engine's cap per call, one relay frame.
pub const RANGE: u64 = zeron_proto::VIDEO_RANGE_MAX_BYTES;
/// Ranges in flight at once.
pub const IN_FLIGHT: usize = 3;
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

/// Fetches the whole video into `file` (via a `.part` file beside it) with
/// [`IN_FLIGHT`] ranges outstanding.
pub async fn download<F, Fut>(file: &Path, fetch: F) -> Result<(), String>
where
    F: Fn(u64) -> Fut,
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
    F: Fn(u64) -> Fut,
    Fut: Future<Output = Result<Range, String>> + 'static,
{
    let first = fetch(0).await?;
    let size = first.size;
    if size > MAX_BYTES {
        return Err("The video is over 100 MB.".into());
    }
    let mut out = std::fs::File::create(part).map_err(|e| e.to_string())?;
    out.write_all(&first.data).map_err(|e| e.to_string())?;
    let mut written = first.data.len() as u64;
    let mut next = written;
    let mut pending: VecDeque<(u64, Pending)> = VecDeque::new();
    while written < size {
        while pending.len() < IN_FLIGHT && next < size {
            pending.push_back((next, Box::pin(fetch(next))));
            next = (next + RANGE).min(size);
        }
        let (at, got) = std::future::poll_fn(|cx| {
            for (_, fut) in pending.iter_mut().skip(1) {
                if let Poll::Ready(result) = fut.as_mut().poll(cx) {
                    // Finished early; it is polled again (and returns at once) when its turn comes.
                    *fut = Box::pin(std::future::ready(result));
                }
            }
            let (at, fut) = pending.front_mut().expect("a range is in flight");
            fut.as_mut().poll(cx).map(|r| (*at, r))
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
        let want = (RANGE.min(size - at)) as usize;
        if got.data.len() != want {
            return Err("The video arrived short.".into());
        }
        out.write_all(&got.data).map_err(|e| e.to_string())?;
        written += got.data.len() as u64;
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

    #[test]
    fn a_video_arrives_in_bounded_ranges_a_few_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let body: Rc<Vec<u8>> = Rc::new((0..(RANGE as usize * 5 + 123)).map(|i| (i % 253) as u8).collect());
        let asked = Rc::new(RefCell::new(Vec::new()));
        let live = Rc::new(RefCell::new((0usize, 0usize)));
        let file = dir.path().join("v.mp4");
        let (b, a, l) = (body.clone(), asked.clone(), live.clone());
        block_on(download(&file, move |offset| {
            let (b, a, l) = (b.clone(), a.clone(), l.clone());
            a.borrow_mut().push(offset);
            async move {
                {
                    let mut l = l.borrow_mut();
                    l.0 += 1;
                    l.1 = l.1.max(l.0);
                }
                // Later ranges finish first, to exercise in-order writing.
                let wait = 30 - (offset / RANGE).min(5) * 5;
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                l.borrow_mut().0 -= 1;
                let end = (offset + RANGE).min(b.len() as u64) as usize;
                Ok(Range { data: b[offset as usize..end].to_vec(), size: b.len() as u64 })
            }
        }))
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), *body);
        let asked = asked.borrow();
        assert_eq!(asked.len(), 6);
        assert!(asked.windows(2).all(|w| w[1] - w[0] == RANGE));
        let most = live.borrow().1;
        assert!(most <= IN_FLIGHT, "at most {IN_FLIGHT} in flight, saw {most}");
    }

    #[test]
    fn a_failed_range_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("v.mp4");
        let err = block_on(download(&file, |offset| async move {
            if offset == 0 {
                Ok(Range { data: vec![0; RANGE as usize], size: RANGE * 3 })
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
