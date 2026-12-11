use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub const ATTACHMENT_LEGACY_CHUNK_BYTES: u64 = 45_000;
pub const ATTACHMENT_FIRST_CHUNK_BYTES: u64 = 128 * 1024;
pub const ATTACHMENT_CHUNK_MAX_BYTES: u64 = 256 * 1024;
pub const ATTACHMENT_READS_IN_FLIGHT: usize = 3;

pub const ATTACHMENT_CHUNK_MAX_REPLY_BYTES: usize =
    (ATTACHMENT_CHUNK_MAX_BYTES as usize).div_ceil(3) * 4 + 4096;

const PACE_TARGET: Duration = Duration::from_secs(4);
const FAST_BYTES_PER_SEC: f64 = 256.0 * 1024.0;
const STEADY_BYTES_PER_SEC: f64 = 64.0 * 1024.0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentChunkRequest {
    #[serde(default)]
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_none_match: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u64>,
}

impl AttachmentChunkRequest {
    pub fn chunk_len(&self) -> u64 {
        self.chunk_bytes.map_or(ATTACHMENT_LEGACY_CHUNK_BYTES, |n| {
            n.clamp(1, ATTACHMENT_CHUNK_MAX_BYTES)
        })
    }

    pub fn to_params(
        &self,
        mut params: serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Value {
        if let Ok(serde_json::Value::Object(extra)) = serde_json::to_value(self) {
            params.extend(extra);
        }
        serde_json::Value::Object(params)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentChunk {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub data: String,
    #[serde(default)]
    pub next_offset: u64,
    #[serde(default = "yes")]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unchanged: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over_limit: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    pub chunk_bytes: u64,
    pub in_flight: usize,
}

pub fn pace(raw_bytes: usize, elapsed: Duration) -> Pace {
    let rate = raw_bytes as f64 / elapsed.as_secs_f64().max(0.001);
    if rate >= FAST_BYTES_PER_SEC {
        return Pace {
            chunk_bytes: ATTACHMENT_CHUNK_MAX_BYTES,
            in_flight: ATTACHMENT_READS_IN_FLIGHT,
        };
    }
    let chunk = (rate * PACE_TARGET.as_secs_f64()) as u64;
    Pace {
        chunk_bytes: chunk.clamp(ATTACHMENT_LEGACY_CHUNK_BYTES, ATTACHMENT_CHUNK_MAX_BYTES),
        in_flight: if rate >= STEADY_BYTES_PER_SEC { 2 } else { 1 },
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChunkedRead {
    pub if_none_match: Option<String>,
    pub max_size: Option<u64>,
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Bytes {
        data: Vec<u8>,
        mime_type: String,
        hash: Option<String>,
    },
    Unchanged {
        mime_type: String,
        hash: String,
        size: u64,
    },
    OverLimit {
        size: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError<E> {
    Call(E),
    Garbled,
    Changed,
    TooLarge,
}

pub async fn read_chunked<E, Fut>(
    options: ChunkedRead,
    mut call: impl FnMut(AttachmentChunkRequest) -> Fut,
    decode: impl Fn(&str) -> Option<Vec<u8>>,
    digest: impl Fn(&[u8]) -> String,
) -> Result<ReadOutcome, ReadError<E>>
where
    Fut: Future<Output = Result<AttachmentChunk, E>>,
{
    let started = Instant::now();
    let first = call(AttachmentChunkRequest {
        offset: 0,
        chunk_bytes: Some(ATTACHMENT_FIRST_CHUNK_BYTES),
        if_none_match: options.if_none_match.clone(),
        max_size: options.max_size,
    })
    .await
    .map_err(ReadError::Call)?;
    if first.unchanged {
        return match (first.hash, first.size) {
            (Some(hash), Some(size)) if options.if_none_match.as_ref() == Some(&hash) => {
                Ok(ReadOutcome::Unchanged {
                    mime_type: first.mime_type,
                    hash,
                    size,
                })
            }
            _ => Err(ReadError::Changed),
        };
    }
    if first.over_limit {
        return Ok(ReadOutcome::OverLimit { size: first.size });
    }
    let data = decode(&first.data).ok_or(ReadError::Garbled)?;
    match (first.size, first.hash.clone()) {
        (Some(size), Some(hash)) => {
            let elapsed = started.elapsed();
            windowed(
                options, first, data, size, hash, elapsed, call, decode, digest,
            )
            .await
        }
        _ => sequential(options, first, data, call, decode).await,
    }
}

async fn sequential<E, Fut>(
    options: ChunkedRead,
    mut chunk: AttachmentChunk,
    mut data: Vec<u8>,
    mut call: impl FnMut(AttachmentChunkRequest) -> Fut,
    decode: impl Fn(&str) -> Option<Vec<u8>>,
) -> Result<ReadOutcome, ReadError<E>>
where
    Fut: Future<Output = Result<AttachmentChunk, E>>,
{
    let mime_type = chunk.mime_type.clone();
    let mut out = Vec::new();
    let mut offset = 0u64;
    loop {
        if chunk.mime_type != mime_type {
            return Err(ReadError::Changed);
        }
        let got = data.len();
        out.append(&mut data);
        if out.len() as u64 > options.limit {
            return Err(ReadError::TooLarge);
        }
        if options.max_size.is_some_and(|max| out.len() as u64 > max) {
            return Ok(ReadOutcome::OverLimit { size: None });
        }
        if chunk.done {
            return Ok(ReadOutcome::Bytes {
                data: out,
                mime_type,
                hash: None,
            });
        }
        if got == 0 || chunk.next_offset <= offset {
            return Err(ReadError::Changed);
        }
        offset = chunk.next_offset;
        chunk = call(AttachmentChunkRequest {
            offset,
            chunk_bytes: Some(ATTACHMENT_CHUNK_MAX_BYTES),
            if_none_match: None,
            max_size: None,
        })
        .await
        .map_err(ReadError::Call)?;
        data = decode(&chunk.data).ok_or(ReadError::Garbled)?;
    }
}

#[allow(clippy::too_many_arguments)]
async fn windowed<E, Fut>(
    options: ChunkedRead,
    first: AttachmentChunk,
    head: Vec<u8>,
    size: u64,
    hash: String,
    elapsed: Duration,
    mut call: impl FnMut(AttachmentChunkRequest) -> Fut,
    decode: impl Fn(&str) -> Option<Vec<u8>>,
    digest: impl Fn(&[u8]) -> String,
) -> Result<ReadOutcome, ReadError<E>>
where
    Fut: Future<Output = Result<AttachmentChunk, E>>,
{
    if size > options.limit {
        return Err(ReadError::TooLarge);
    }
    if options.max_size.is_some_and(|max| size > max) {
        return Ok(ReadOutcome::OverLimit { size: Some(size) });
    }
    let mime_type = first.mime_type.clone();
    let got = head.len() as u64;
    if got > size
        || first.next_offset != got
        || (got == 0 && size > 0)
        || first.done != (got == size)
    {
        return Err(ReadError::Changed);
    }
    let mut out = vec![0u8; size as usize];
    out[..head.len()].copy_from_slice(&head);
    if got < size {
        let pace = pace(head.len(), elapsed);
        let step = pace.chunk_bytes.clamp(1, ATTACHMENT_CHUNK_MAX_BYTES);
        let mut offsets = (got..size).step_by(step as usize);
        let mut pending: Vec<(u64, Pin<Box<Fut>>)> = Vec::new();
        loop {
            while pending.len() < pace.in_flight {
                let Some(offset) = offsets.next() else { break };
                let future = call(AttachmentChunkRequest {
                    offset,
                    chunk_bytes: Some(step),
                    if_none_match: None,
                    max_size: None,
                });
                pending.push((offset, Box::pin(future)));
            }
            if pending.is_empty() {
                break;
            }
            let (offset, reply) = std::future::poll_fn(|cx| {
                let ready =
                    pending
                        .iter_mut()
                        .enumerate()
                        .find_map(|(at, (_, future))| match future.as_mut().poll(cx) {
                            Poll::Ready(reply) => Some((at, reply)),
                            Poll::Pending => None,
                        });
                match ready {
                    Some((at, reply)) => Poll::Ready((pending.swap_remove(at).0, reply)),
                    None => Poll::Pending,
                }
            })
            .await;
            let chunk = reply.map_err(ReadError::Call)?;
            let piece = decode(&chunk.data).ok_or(ReadError::Garbled)?;
            let want = step.min(size - offset);
            if chunk.hash.as_ref() != Some(&hash)
                || chunk.size != Some(size)
                || chunk.mime_type != mime_type
                || piece.len() as u64 != want
                || chunk.next_offset != offset + want
            {
                return Err(ReadError::Changed);
            }
            out[offset as usize..(offset + want) as usize].copy_from_slice(&piece);
        }
    }
    if digest(&out) != hash {
        return Err(ReadError::Changed);
    }
    Ok(ReadOutcome::Bytes {
        data: out,
        mime_type,
        hash: Some(hash),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::task::{Context, Waker};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sum(bytes: &[u8]) -> String {
        let mut h: u64 = 1469598103934665603;
        for b in bytes {
            h = (h ^ u64::from(*b)).wrapping_mul(1099511628211);
        }
        format!("{h:016x}")
    }

    fn decode(text: &str) -> Option<Vec<u8>> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
            .collect()
    }

    #[derive(Default)]
    struct Host {
        file: Vec<u8>,
        legacy: bool,
        calls: Vec<AttachmentChunkRequest>,
        swap_after: Option<(usize, Vec<u8>)>,
        polls_before_ready: usize,
        most_in_flight: usize,
        in_flight: usize,
    }

    impl Host {
        fn reply(&mut self, req: &AttachmentChunkRequest) -> AttachmentChunk {
            if let Some((after, next)) = &self.swap_after
                && self.calls.len() > *after
            {
                self.file = next.clone();
            }
            let size = self.file.len() as u64;
            let hash = sum(&self.file);
            let modern = !self.legacy;
            if modern && req.if_none_match.as_ref() == Some(&hash) {
                return AttachmentChunk {
                    mime_type: "image/png".into(),
                    next_offset: size,
                    done: true,
                    size: Some(size),
                    hash: Some(hash),
                    unchanged: true,
                    ..Default::default()
                };
            }
            if modern && req.max_size.is_some_and(|max| size > max) {
                return AttachmentChunk {
                    mime_type: "image/png".into(),
                    size: Some(size),
                    hash: Some(hash),
                    over_limit: true,
                    done: false,
                    ..Default::default()
                };
            }
            let len = if self.legacy {
                ATTACHMENT_LEGACY_CHUNK_BYTES
            } else {
                req.chunk_len()
            };
            let start = req.offset.min(size);
            let end = (start + len).min(size);
            AttachmentChunk {
                name: "a.png".into(),
                mime_type: "image/png".into(),
                data: hex(&self.file[start as usize..end as usize]),
                next_offset: end,
                done: end >= size,
                size: modern.then_some(size),
                hash: modern.then_some(hash),
                ..Default::default()
            }
        }
    }

    struct Slow {
        host: Rc<RefCell<Host>>,
        req: AttachmentChunkRequest,
        polls: usize,
        started: bool,
    }

    impl Future for Slow {
        type Output = Result<AttachmentChunk, String>;
        fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            let this = &mut *self;
            let mut host = this.host.borrow_mut();
            if !this.started {
                this.started = true;
                host.in_flight += 1;
                host.most_in_flight = host.most_in_flight.max(host.in_flight);
                return Poll::Pending;
            }
            if this.polls < host.polls_before_ready {
                this.polls += 1;
                return Poll::Pending;
            }
            host.in_flight -= 1;
            let reply = host.reply(&this.req);
            host.calls.push(this.req.clone());
            Poll::Ready(Ok(reply))
        }
    }

    fn read(
        host: &Rc<RefCell<Host>>,
        options: ChunkedRead,
    ) -> Result<ReadOutcome, ReadError<String>> {
        let host = host.clone();
        block_on(read_chunked(
            options,
            move |req| Slow {
                host: host.clone(),
                req,
                polls: 0,
                started: false,
            },
            decode,
            sum,
        ))
    }

    fn image(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn options() -> ChunkedRead {
        ChunkedRead {
            limit: 64 << 20,
            ..Default::default()
        }
    }

    #[test]
    fn a_modern_host_sends_big_chunks_with_several_in_flight() {
        let file = image(3 * 1024 * 1024 + 17);
        let host = Rc::new(RefCell::new(Host {
            file: file.clone(),
            polls_before_ready: 2,
            ..Default::default()
        }));
        let got = read(&host, options()).unwrap();
        let ReadOutcome::Bytes { data, hash, .. } = got else {
            panic!("{got:?}")
        };
        assert_eq!(data, file);
        assert_eq!(hash, Some(sum(&file)));
        let host = host.borrow();
        assert_eq!(
            host.calls[0].chunk_bytes,
            Some(ATTACHMENT_FIRST_CHUNK_BYTES)
        );
        assert!(
            host.calls[1..]
                .iter()
                .all(|c| c.chunk_bytes == Some(ATTACHMENT_CHUNK_MAX_BYTES))
        );
        assert_eq!(
            host.calls.len(),
            1 + (file.len() - 128 * 1024).div_ceil(256 * 1024)
        );
        assert_eq!(host.most_in_flight, ATTACHMENT_READS_IN_FLIGHT);
    }

    #[test]
    fn an_older_host_is_read_one_45_kb_chunk_at_a_time() {
        let file = image(200_000);
        let host = Rc::new(RefCell::new(Host {
            file: file.clone(),
            legacy: true,
            ..Default::default()
        }));
        let got = read(&host, options()).unwrap();
        assert_eq!(
            got,
            ReadOutcome::Bytes {
                data: file,
                mime_type: "image/png".into(),
                hash: None
            }
        );
        let host = host.borrow();
        assert_eq!(host.calls.len(), 5);
        assert_eq!(host.most_in_flight, 1);
        let offsets: Vec<u64> = host.calls.iter().map(|c| c.offset).collect();
        assert_eq!(offsets, [0, 45_000, 90_000, 135_000, 180_000]);
    }

    #[test]
    fn a_known_hash_skips_the_download() {
        let file = image(5 * 1024 * 1024);
        let host = Rc::new(RefCell::new(Host {
            file: file.clone(),
            ..Default::default()
        }));
        let got = read(
            &host,
            ChunkedRead {
                if_none_match: Some(sum(&file)),
                ..options()
            },
        )
        .unwrap();
        assert_eq!(
            got,
            ReadOutcome::Unchanged {
                mime_type: "image/png".into(),
                hash: sum(&file),
                size: file.len() as u64
            }
        );
        assert_eq!(host.borrow().calls.len(), 1);
    }

    #[test]
    fn a_stale_hash_downloads_the_new_bytes() {
        let file = image(300_000);
        let host = Rc::new(RefCell::new(Host {
            file: file.clone(),
            ..Default::default()
        }));
        let got = read(
            &host,
            ChunkedRead {
                if_none_match: Some("old".into()),
                ..options()
            },
        )
        .unwrap();
        assert!(matches!(got, ReadOutcome::Bytes { ref data, .. } if *data == file));
    }

    #[test]
    fn a_big_image_over_the_cap_is_not_fetched() {
        let host = Rc::new(RefCell::new(Host {
            file: image(3 << 20),
            ..Default::default()
        }));
        let got = read(
            &host,
            ChunkedRead {
                max_size: Some(2 << 20),
                ..options()
            },
        )
        .unwrap();
        assert_eq!(
            got,
            ReadOutcome::OverLimit {
                size: Some(3 << 20)
            }
        );
        assert_eq!(host.borrow().calls.len(), 1);
    }

    #[test]
    fn an_older_host_stops_once_past_the_cap() {
        let host = Rc::new(RefCell::new(Host {
            file: image(3 << 20),
            legacy: true,
            ..Default::default()
        }));
        let got = read(
            &host,
            ChunkedRead {
                max_size: Some(100_000),
                ..options()
            },
        )
        .unwrap();
        assert_eq!(got, ReadOutcome::OverLimit { size: None });
        assert_eq!(host.borrow().calls.len(), 3);
    }

    #[test]
    fn a_file_that_changes_mid_read_is_refused() {
        let file = image(1 << 20);
        let mut next = file.clone();
        next[900_000] ^= 1;
        let host = Rc::new(RefCell::new(Host {
            file,
            swap_after: Some((2, next)),
            ..Default::default()
        }));
        assert_eq!(read(&host, options()), Err(ReadError::Changed));
    }

    #[test]
    fn a_file_past_the_hard_limit_is_refused_up_front() {
        let host = Rc::new(RefCell::new(Host {
            file: image(2 << 20),
            ..Default::default()
        }));
        assert_eq!(
            read(
                &host,
                ChunkedRead {
                    limit: 1 << 20,
                    ..options()
                }
            ),
            Err(ReadError::TooLarge)
        );
        assert_eq!(host.borrow().calls.len(), 1);
    }

    #[test]
    fn small_and_empty_files_take_one_call() {
        for len in [0, 10, ATTACHMENT_FIRST_CHUNK_BYTES as usize] {
            let file = image(len);
            let host = Rc::new(RefCell::new(Host {
                file: file.clone(),
                ..Default::default()
            }));
            let got = read(&host, options()).unwrap();
            assert!(
                matches!(got, ReadOutcome::Bytes { ref data, .. } if *data == file),
                "{len}"
            );
            assert_eq!(host.borrow().calls.len(), 1, "{len}");
        }
    }

    #[test]
    fn slow_links_get_smaller_chunks_and_fewer_in_flight() {
        let fast = pace(128 * 1024, Duration::from_millis(200));
        assert_eq!(
            fast,
            Pace {
                chunk_bytes: ATTACHMENT_CHUNK_MAX_BYTES,
                in_flight: 3
            }
        );
        let middling = pace(128 * 1024, Duration::from_secs(1));
        assert_eq!(middling.in_flight, 2);
        assert_eq!(middling.chunk_bytes, ATTACHMENT_CHUNK_MAX_BYTES);
        let slow = pace(128 * 1024, Duration::from_secs(8));
        assert_eq!(
            slow,
            Pace {
                chunk_bytes: 65_536,
                in_flight: 1
            }
        );
        let crawling = pace(128 * 1024, Duration::from_secs(40));
        assert_eq!(
            crawling,
            Pace {
                chunk_bytes: ATTACHMENT_LEGACY_CHUNK_BYTES,
                in_flight: 1
            }
        );
    }

    #[test]
    fn a_full_chunk_reply_fits_one_relay_frame() {
        let reply = AttachmentChunk {
            name: "x".repeat(255),
            mime_type: "image/webp".into(),
            data: "A".repeat((ATTACHMENT_CHUNK_MAX_BYTES as usize).div_ceil(3) * 4),
            next_offset: u64::MAX,
            done: false,
            size: Some(u64::MAX),
            hash: Some("f".repeat(64)),
            ..Default::default()
        };
        let text =
            serde_json::to_string(&serde_json::json!({ "id": u64::MAX, "ok": reply })).unwrap();
        assert!(
            text.len() <= ATTACHMENT_CHUNK_MAX_REPLY_BYTES,
            "{}",
            text.len()
        );
        assert!(ATTACHMENT_CHUNK_MAX_REPLY_BYTES <= 512 * 1024);
    }

    #[test]
    fn old_and_new_replies_parse_both_ways() {
        let old: AttachmentChunk = serde_json::from_str(
            r#"{"name":"a","mimeType":"image/png","data":"","nextOffset":5,"done":false}"#,
        )
        .unwrap();
        assert_eq!(
            (old.size, old.hash.as_deref(), old.unchanged),
            (None, None, false)
        );
        let req = AttachmentChunkRequest {
            offset: 3,
            ..Default::default()
        };
        let mut base = serde_json::Map::new();
        base.insert("path".into(), "/a.png".into());
        assert_eq!(
            req.to_params(base),
            serde_json::json!({ "path": "/a.png", "offset": 3 })
        );
    }
}
