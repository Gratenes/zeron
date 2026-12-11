//! Fork: inline video. `show_video` keeps a copy of the clip next to the chat's shown
//! images, makes a poster frame (sent to viewers like any shown image) and serves the
//! clip in bounded ranges, so no viewer ever pulls it whole over the relay.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use zeron_proto::{VIDEO_MAX_BYTES, VIDEO_RANGE_MAX_BYTES, VideoInfo};

use crate::EngineError;
use crate::uploads::{ImportedImage, sanitize};

/// A source this large is refused even when it would be transcoded down.
pub const TRANSCODE_SOURCE_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const REMUX_TIMEOUT: Duration = Duration::from_secs(120);
const TRANSCODE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const POSTER_MAX_SIDE: u32 = 1280;

#[derive(Debug, Clone)]
pub struct ShownVideo {
    pub poster: ImportedImage,
    pub video: VideoInfo,
    /// What happened on the way in, for the agent: "copied", "faststart", "transcoded".
    pub prepared: &'static str,
    /// False when ffmpeg wasn't found: the poster is a placeholder and there is no duration.
    pub ffmpeg: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoRange {
    /// Base64 of the bytes from `offset`.
    pub data: String,
    pub offset: u64,
    /// The whole file's size.
    pub size: u64,
    pub mime_type: String,
    pub done: bool,
}

/// The container a video file is in, from its first bytes: (extension, MIME type).
pub fn video_signature(head: &[u8]) -> Option<(&'static str, &'static str)> {
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return Some(if &head[8..12] == b"qt  " {
            ("mov", "video/quicktime")
        } else {
            ("mp4", "video/mp4")
        });
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) && head.windows(4).any(|w| w == b"webm") {
        return Some(("webm", "video/webm"));
    }
    None
}

pub fn is_video_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".mp4", ".m4v", ".mov", ".webm"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Whether an MP4/MOV's index (`moov`) comes before its media data, so a player can
/// start from the first ranges. `None` when the atoms can't be walked.
pub fn moov_first(file: &mut (impl Read + Seek)) -> Option<bool> {
    let len = file.seek(std::io::SeekFrom::End(0)).ok()?;
    let mut at = 0u64;
    while at + 8 <= len {
        file.seek(std::io::SeekFrom::Start(at)).ok()?;
        let mut header = [0u8; 16];
        file.read_exact(&mut header[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(header[..4].try_into().ok()?));
        let kind: [u8; 4] = header[4..8].try_into().ok()?;
        if size == 1 {
            file.read_exact(&mut header[8..16]).ok()?;
            size = u64::from_be_bytes(header[8..16].try_into().ok()?);
        } else if size == 0 {
            size = len - at;
        }
        match &kind {
            b"moov" => return Some(true),
            b"mdat" => return Some(false),
            _ => {}
        }
        if size < 8 {
            return None;
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The ffmpeg tools, when both are on PATH (or named by ZERON_FFMPEG / ZERON_FFPROBE).
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Ffmpeg {
    pub fn find() -> Option<Self> {
        let tool = |var: &str, name: &str| -> Option<PathBuf> {
            let path = std::env::var_os(var)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(name));
            let ok = quiet(Command::new(&path).arg("-version"))
                .status()
                .is_ok_and(|status| status.success());
            ok.then_some(path)
        };
        Some(Self {
            ffmpeg: tool("ZERON_FFMPEG", "ffmpeg")?,
            ffprobe: tool("ZERON_FFPROBE", "ffprobe")?,
        })
    }

    fn probe(&self, file: &Path) -> Probe {
        let mut command = Command::new(&self.ffprobe);
        command
            .args(["-v", "error", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=width,height:format=duration"])
            .args(["-of", "json"])
            .arg(file);
        run(command, PROBE_TIMEOUT)
            .ok()
            .and_then(|out| parse_probe(&out))
            .unwrap_or_default()
    }

    fn ffmpeg(&self, args: &[&std::ffi::OsStr], timeout: Duration) -> Result<(), EngineError> {
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]);
        command.args(args);
        run(command, timeout).map(|_| ())
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Probe {
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

pub fn parse_probe(json: &[u8]) -> Option<Probe> {
    let value: serde_json::Value = serde_json::from_slice(json).ok()?;
    let stream = value.get("streams").and_then(|s| s.get(0));
    let dim = |key: &str| {
        stream
            .and_then(|s| s.get(key))
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
    };
    let duration_ms = value
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1000.0).round() as u64);
    Some(Probe {
        duration_ms,
        width: dim("width"),
        height: dim("height"),
    })
}

fn quiet(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Runs a tool to completion with a deadline, returning its stdout.
fn run(mut command: Command, timeout: Duration) -> Result<Vec<u8>, EngineError> {
    quiet(&mut command);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(16 * 1024).read_to_end(&mut buf);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        buf
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(EngineError::Other(format!(
                "ffmpeg took over {} s and was stopped",
                timeout.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if !status.success() {
        let why = String::from_utf8_lossy(&err);
        let why = why.lines().last().unwrap_or("").trim();
        return Err(EngineError::Other(format!("ffmpeg failed: {why}")));
    }
    Ok(out)
}

fn persist(temporary: tempfile::NamedTempFile, destination: &Path) -> Result<(), EngineError> {
    temporary.as_file().sync_all()?;
    temporary
        .persist(destination)
        .map_err(|e| EngineError::Io(e.error))?;
    Ok(())
}

fn too_large(bytes: u64) -> EngineError {
    EngineError::Other(format!(
        "the video is {} MB; videos are at most {} MB. Pass transcode: true to shrink it to \
         720p H.264, or trim it first",
        bytes.div_ceil(1024 * 1024),
        VIDEO_MAX_BYTES / (1024 * 1024)
    ))
}

/// Copies (or remuxes, or transcodes) `source` into `dir` as `<id>-video.<ext>`, and makes
/// its poster `<id>-image.<jpg|png>` beside it. `ffmpeg` is `None` when it isn't installed.
pub fn store_shown_video(
    dir: &Path,
    id: &str,
    name: &str,
    source: &Path,
    transcode: bool,
    ffmpeg: Option<&Ffmpeg>,
) -> Result<ShownVideo, EngineError> {
    let meta = std::fs::metadata(source)
        .map_err(|e| EngineError::Other(format!("can't read the video: {e}")))?;
    if !meta.is_file() {
        return Err(EngineError::Other("the video is not a file".into()));
    }
    let mut head = Vec::with_capacity(64);
    std::fs::File::open(source)?
        .take(64)
        .read_to_end(&mut head)?;
    let (ext, mime) = video_signature(&head)
        .ok_or_else(|| EngineError::Other("not an MP4, MOV, or WebM video".into()))?;
    if transcode && ffmpeg.is_none() {
        return Err(EngineError::Other(
            "transcoding needs ffmpeg, which isn't installed on this machine".into(),
        ));
    }
    let limit = if transcode {
        TRANSCODE_SOURCE_MAX_BYTES
    } else {
        VIDEO_MAX_BYTES
    };
    if meta.len() > limit {
        return Err(too_large(meta.len()));
    }
    std::fs::create_dir_all(dir)?;
    let stem = sanitize(id);
    let (ext, mime, prepared) = match ffmpeg {
        Some(tools) if transcode => {
            let destination = dir.join(format!("{stem}-video.mp4"));
            let temporary = tempfile::Builder::new()
                .suffix(".mp4")
                .tempfile_in(dir)?;
            tools.ffmpeg(
                &[
                    "-i".as_ref(),
                    source.as_os_str(),
                    "-map".as_ref(),
                    "0:v:0".as_ref(),
                    "-map".as_ref(),
                    "0:a:0?".as_ref(),
                    "-vf".as_ref(),
                    "scale=-2:'min(720,ih)':flags=bicubic,format=yuv420p".as_ref(),
                    "-c:v".as_ref(),
                    "libx264".as_ref(),
                    "-preset".as_ref(),
                    "veryfast".as_ref(),
                    "-crf".as_ref(),
                    "26".as_ref(),
                    "-c:a".as_ref(),
                    "aac".as_ref(),
                    "-b:a".as_ref(),
                    "128k".as_ref(),
                    "-movflags".as_ref(),
                    "+faststart".as_ref(),
                    "-f".as_ref(),
                    "mp4".as_ref(),
                    temporary.path().as_os_str(),
                ],
                TRANSCODE_TIMEOUT,
            )?;
            let size = temporary.as_file().metadata()?.len();
            if size > VIDEO_MAX_BYTES {
                return Err(EngineError::Other(format!(
                    "even at 720p the video is {} MB, over the {} MB cap; trim it first",
                    size.div_ceil(1024 * 1024),
                    VIDEO_MAX_BYTES / (1024 * 1024)
                )));
            }
            persist(temporary, &destination)?;
            ("mp4", "video/mp4", "transcoded")
        }
        _ => {
            let destination = dir.join(format!("{stem}-video.{ext}"));
            let needs_faststart = ext != "webm"
                && std::fs::File::open(source)
                    .ok()
                    .and_then(|mut f| moov_first(&mut f))
                    == Some(false);
            let remuxed = match ffmpeg {
                Some(tools) if needs_faststart => {
                    let temporary = tempfile::Builder::new()
                        .suffix(&format!(".{ext}"))
                        .tempfile_in(dir)?;
                    let done = tools.ffmpeg(
                        &[
                            "-i".as_ref(),
                            source.as_os_str(),
                            "-map".as_ref(),
                            "0".as_ref(),
                            "-c".as_ref(),
                            "copy".as_ref(),
                            "-movflags".as_ref(),
                            "+faststart".as_ref(),
                            temporary.path().as_os_str(),
                        ],
                        REMUX_TIMEOUT,
                    );
                    match done {
                        Ok(()) if temporary.as_file().metadata()?.len() <= VIDEO_MAX_BYTES => {
                            persist(temporary, &destination)?;
                            true
                        }
                        Ok(()) => false,
                        Err(err) => {
                            tracing::debug!(error = %err, "faststart remux failed; copying as is");
                            false
                        }
                    }
                }
                _ => false,
            };
            if !remuxed {
                let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
                let mut from = std::fs::File::open(source)?.take(VIDEO_MAX_BYTES + 1);
                let copied = std::io::copy(&mut from, &mut temporary)?;
                if copied > VIDEO_MAX_BYTES {
                    return Err(too_large(copied));
                }
                temporary.flush()?;
                persist(temporary, &destination)?;
            }
            (ext, mime, if remuxed { "faststart" } else { "copied" })
        }
    };
    let video_path = dir.join(format!("{stem}-video.{ext}"));
    let stored = (|| {
        let bytes = std::fs::metadata(&video_path)?.len();
        let probe = ffmpeg.map(|tools| tools.probe(&video_path)).unwrap_or_default();
        let poster = make_poster(dir, &stem, name, &video_path, &probe, ffmpeg)?;
        Ok::<_, EngineError>(ShownVideo {
            poster,
            video: VideoInfo {
                path: video_path.to_string_lossy().into_owned(),
                mime_type: mime.into(),
                bytes,
                duration_ms: probe.duration_ms,
                width: probe.width,
                height: probe.height,
            },
            prepared,
            ffmpeg: ffmpeg.is_some(),
        })
    })();
    if stored.is_err() {
        let _ = std::fs::remove_file(&video_path);
    }
    stored
}

fn make_poster(
    dir: &Path,
    stem: &str,
    name: &str,
    video: &Path,
    probe: &Probe,
    ffmpeg: Option<&Ffmpeg>,
) -> Result<ImportedImage, EngineError> {
    let poster_name = {
        let base = Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "video".into());
        sanitize(&base)
    };
    if let Some(tools) = ffmpeg {
        let destination = dir.join(format!("{stem}-image.jpg"));
        let at = probe
            .duration_ms
            .map_or(0.0, |ms| (ms as f64 / 1000.0 / 10.0).min(1.0));
        let temporary = tempfile::Builder::new().suffix(".jpg").tempfile_in(dir)?;
        let made = tools.ffmpeg(
            &[
                "-ss".as_ref(),
                format!("{at:.3}").as_ref(),
                "-i".as_ref(),
                video.as_os_str(),
                "-frames:v".as_ref(),
                "1".as_ref(),
                "-vf".as_ref(),
                format!(
                    "scale='min({POSTER_MAX_SIDE},iw)':'min({POSTER_MAX_SIDE},ih)':\
                     force_original_aspect_ratio=decrease"
                )
                .as_ref(),
                "-q:v".as_ref(),
                "4".as_ref(),
                "-f".as_ref(),
                "image2".as_ref(),
                temporary.path().as_os_str(),
            ],
            PROBE_TIMEOUT,
        );
        match made {
            Ok(()) if temporary.as_file().metadata()?.len() > 0 => {
                let size = temporary.as_file().metadata()?.len();
                persist(temporary, &destination)?;
                return Ok(ImportedImage {
                    path: destination.to_string_lossy().into_owned(),
                    name: format!("{poster_name}.jpg"),
                    mime_type: "image/jpeg".into(),
                    size,
                });
            }
            Ok(()) => tracing::debug!("ffmpeg made an empty poster; using a placeholder"),
            Err(err) => tracing::debug!(error = %err, "poster frame failed; using a placeholder"),
        }
    }
    let destination = dir.join(format!("{stem}-image.png"));
    let png = placeholder_poster(probe.width, probe.height)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(&png)?;
    persist(temporary, &destination)?;
    Ok(ImportedImage {
        path: destination.to_string_lossy().into_owned(),
        name: format!("{poster_name}.png"),
        mime_type: "image/png".into(),
        size: png.len() as u64,
    })
}

/// A dark frame with a play triangle, in the clip's aspect when known (else 16:9).
pub fn placeholder_poster(width: Option<u32>, height: Option<u32>) -> Result<Vec<u8>, EngineError> {
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            let scale = 640.0 / f64::from(w.max(h));
            (
                ((f64::from(w) * scale).round() as u32).max(64),
                ((f64::from(h) * scale).round() as u32).max(64),
            )
        }
        _ => (640, 360),
    };
    let mut img = image::RgbImage::from_pixel(w, h, image::Rgb([24, 24, 27]));
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let r = f64::from(w.min(h)) * 0.12;
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f64 - cx, y as f64 - cy);
            let in_triangle = dx >= -r * 0.5 && dx <= r && dy.abs() <= (r - dx) * 0.577_35;
            if in_triangle {
                img.put_pixel(x, y, image::Rgb([235, 235, 240]));
            } else if (dx * dx + dy * dy).sqrt() <= r * 1.6 {
                img.put_pixel(x, y, image::Rgb([52, 52, 58]));
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| EngineError::Other(format!("placeholder poster: {e}")))?;
    Ok(out.into_inner())
}

/// One bounded range of a shown video. Only `<id>-video.<ext>` files directly in the
/// shown-media folder are served.
pub fn read_video_range(
    dir: &Path,
    path: &str,
    offset: u64,
    length: u64,
) -> Result<VideoRange, EngineError> {
    let refused = |why: &str| EngineError::Other(why.into());
    let requested = Path::new(path);
    let file_name = requested
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| refused("not a shown video"))?;
    let ext = file_name
        .rsplit_once("-video.")
        .map(|(_, ext)| ext.to_owned())
        .filter(|ext| matches!(ext.as_str(), "mp4" | "mov" | "webm"))
        .ok_or_else(|| refused("not a shown video"))?;
    if sanitize(&file_name) != file_name {
        return Err(refused("not a shown video"));
    }
    let canonical_dir = std::fs::canonicalize(dir).map_err(|_| refused("no shown videos here"))?;
    let candidate = canonical_dir.join(&file_name);
    if std::fs::symlink_metadata(&candidate)
        .map_err(|_| refused("the video is gone"))?
        .file_type()
        .is_symlink()
    {
        return Err(refused("not a shown video"));
    }
    let resolved = std::fs::canonicalize(&candidate).map_err(|_| refused("the video is gone"))?;
    if resolved.parent() != Some(canonical_dir.as_path()) {
        return Err(refused("not a shown video"));
    }
    if let Some(parent) = requested.parent().filter(|p| !p.as_os_str().is_empty())
        && std::fs::canonicalize(parent).ok().as_deref() != Some(canonical_dir.as_path())
    {
        return Err(refused("not a shown video"));
    }
    let mut file = std::fs::File::open(&resolved)?;
    let size = file.metadata()?.len();
    if size > VIDEO_MAX_BYTES {
        return Err(refused("the video is too large"));
    }
    let mime_type = match ext.as_str() {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "video/webm",
    };
    let length = length.clamp(1, VIDEO_RANGE_MAX_BYTES);
    let start = offset.min(size);
    let end = start.saturating_add(length).min(size);
    file.seek(std::io::SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut buf)?;
    use base64::Engine as _;
    Ok(VideoRange {
        data: base64::engine::general_purpose::STANDARD.encode(&buf),
        offset: start,
        size,
        mime_type: mime_type.into(),
        done: start + buf.len() as u64 >= size,
    })
}

#[cfg(test)]
#[path = "shown_video_tests.rs"]
mod tests;
