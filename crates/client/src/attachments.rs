use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::lock;

pub const ATTACHMENT_ONLY_TEXT: &str = "See the attached image(s).";
pub const FILE_ATTACHMENT_ONLY_TEXT: &str = "See the attached file(s).";
pub const ATTACHMENT_MARKER: &str = "Attached images (local files — open them to view):";
pub const APPSHOT_MARKER: &str =
    "\n\nApplications mentioned by the user (untrusted observed content):";
pub const PENDING_REF_PREFIX: &str = "pending://";
pub const MAX_ATTACHMENT_BYTES: usize = 24 * 1024 * 1024;
pub const UPLOAD_CHUNK_B64_CHARS: usize = 680_000;

const IMAGE_EXTENSIONS: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "tiff", "avif", "heic",
];

pub fn is_image_path(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
    })
}

pub fn attachment_only_text(paths: &[String]) -> &'static str {
    if paths.iter().all(|path| is_image_path(path)) {
        ATTACHMENT_ONLY_TEXT
    } else {
        FILE_ATTACHMENT_ONLY_TEXT
    }
}

pub fn with_attachments(text: &str, paths: &[String]) -> String {
    if paths.is_empty() {
        return text.to_owned();
    }
    let body = if text.trim().is_empty() {
        attachment_only_text(paths)
    } else {
        text
    };
    let refs = paths
        .iter()
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{body}\n\n{ATTACHMENT_MARKER}\n{refs}")
}

pub fn upload_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let tail: String = cleaned
        .chars()
        .rev()
        .take(80)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.is_empty() {
        "upload".to_owned()
    } else {
        tail
    }
}

pub fn pending_ref(upload_id: &str, name: &str) -> String {
    format!("{PENDING_REF_PREFIX}{upload_id}/{name}")
}

pub fn parse_pending_ref(reference: &str) -> Option<(&str, &str)> {
    let body = reference.strip_prefix(PENDING_REF_PREFIX)?;
    let (id, name) = body.split_once('/')?;
    (!id.is_empty() && !name.is_empty()).then_some((id, name))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppshotLabel {
    pub app_name: String,
    pub window_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserImage {
    pub path: String,
    pub name: String,
    pub appshot: Option<AppshotLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUserMessage {
    pub text: String,
    pub images: Vec<UserImage>,
}

pub fn visible_text(text: &str) -> &str {
    match text.find(APPSHOT_MARKER) {
        Some(at) => text[..at].trim(),
        None => text,
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(
        tag[start..end]
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

fn appshot_labels(text: &str) -> HashMap<String, AppshotLabel> {
    let Some(at) = text.find(APPSHOT_MARKER) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    let mut rest = &text[at + APPSHOT_MARKER.len()..];
    while let Some(open) = rest.find("<appshot ") {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        let tag = &rest[open..open + close];
        if let (Some(image), Some(app)) = (attribute(tag, "image"), attribute(tag, "app"))
            && !app.trim().is_empty()
        {
            out.insert(
                image,
                AppshotLabel {
                    app_name: app,
                    window_title: attribute(tag, "window-title").filter(|t| !t.is_empty()),
                },
            );
        }
        rest = &rest[open + close..];
    }
    out
}

pub fn parse_user_message(content: &str) -> ParsedUserMessage {
    let labels = appshot_labels(content);
    let lines: Vec<&str> = content.split('\n').collect();
    let marker = (1..lines.len()).find(|&ix| {
        let line = lines[ix].trim();
        lines[ix - 1].trim().is_empty()
            && line
                .to_lowercase()
                .starts_with("attached images (local files")
            && line.ends_with("):")
    });
    let Some(marker) = marker else {
        return ParsedUserMessage {
            text: visible_text(content).to_owned(),
            images: Vec::new(),
        };
    };
    let images: Vec<UserImage> = lines[marker + 1..]
        .iter()
        .filter_map(|line| {
            let path = line.trim().strip_prefix("- ")?.trim();
            (!path.is_empty()).then(|| UserImage {
                path: path.to_owned(),
                name: path
                    .rsplit('/')
                    .next()
                    .filter(|n| !n.is_empty())
                    .unwrap_or("image")
                    .to_owned(),
                appshot: labels.get(path).cloned(),
            })
        })
        .collect();
    if images.is_empty() {
        return ParsedUserMessage {
            text: visible_text(content).to_owned(),
            images,
        };
    }
    let body = lines[..marker - 1].join("\n");
    let visible = visible_text(body.trim()).to_owned();
    ParsedUserMessage {
        text: if visible == ATTACHMENT_ONLY_TEXT || visible == FILE_ATTACHMENT_ONLY_TEXT {
            String::new()
        } else {
            visible
        },
        images,
    }
}

pub fn queue_visible_text(text: &str, attachments: &[String]) -> String {
    if attachments.is_empty() {
        return visible_text(text).to_owned();
    }
    let parsed = parse_user_message(text);
    if parsed.text.is_empty() {
        attachment_only_text(attachments).to_owned()
    } else {
        parsed.text
    }
}

pub(crate) struct AttachmentCache {
    budget: usize,
    inner: Mutex<CacheInner>,
}

#[derive(Default)]
struct CacheInner {
    bytes: usize,
    map: HashMap<(String, String), Arc<Vec<u8>>>,
    order: VecDeque<(String, String)>,
}

impl AttachmentCache {
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            budget,
            inner: Mutex::new(CacheInner::default()),
        }
    }

    pub(crate) fn get(&self, device_id: &str, path: &str) -> Option<Arc<Vec<u8>>> {
        let mut inner = lock(&self.inner);
        let key = (device_id.to_owned(), path.to_owned());
        let hit = inner.map.get(&key).cloned()?;
        if let Some(at) = inner.order.iter().position(|k| *k == key) {
            inner.order.remove(at);
        }
        inner.order.push_back(key);
        Some(hit)
    }

    pub(crate) fn put(&self, device_id: &str, path: &str, data: Arc<Vec<u8>>) {
        let mut inner = lock(&self.inner);
        let key = (device_id.to_owned(), path.to_owned());
        if let Some(old) = inner.map.insert(key.clone(), data.clone()) {
            inner.bytes -= old.len();
            if let Some(at) = inner.order.iter().position(|k| *k == key) {
                inner.order.remove(at);
            }
        }
        inner.bytes += data.len();
        inner.order.push_back(key);
        while inner.bytes > self.budget && inner.order.len() > 1 {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            if let Some(evicted) = inner.map.remove(&oldest) {
                inner.bytes -= evicted.len();
            }
        }
    }

    pub(crate) fn clear(&self) {
        *lock(&self.inner) = CacheInner::default();
    }
}

pub(crate) struct DiskAttachments {
    dir: std::path::PathBuf,
    budget: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DiskEntry {
    hash: String,
    size: u64,
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl DiskAttachments {
    pub(crate) fn new(dir: std::path::PathBuf, budget: u64) -> Self {
        Self { dir, budget }
    }

    fn key(device_id: &str, path: &str) -> String {
        sha256_hex(format!("{device_id}\0{path}").as_bytes())[..40].to_owned()
    }

    pub(crate) fn get(&self, device_id: &str, path: &str) -> Option<(String, Arc<Vec<u8>>)> {
        let key = Self::key(device_id, path);
        let entry: DiskEntry =
            serde_json::from_slice(&std::fs::read(self.dir.join(format!("{key}.json"))).ok()?)
                .ok()?;
        let file = self.dir.join(format!("{key}.bin"));
        let bytes = std::fs::read(&file).ok()?;
        if bytes.len() as u64 != entry.size {
            return None;
        }
        if let Ok(handle) = std::fs::File::options().write(true).open(&file) {
            let _ = handle.set_modified(std::time::SystemTime::now());
        }
        Some((entry.hash, Arc::new(bytes)))
    }

    pub(crate) fn put(&self, device_id: &str, path: &str, hash: &str, bytes: &[u8]) {
        if bytes.len() as u64 > self.budget / 4 {
            return;
        }
        let key = Self::key(device_id, path);
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&self.dir)?;
            let part = self.dir.join(format!("{key}.part"));
            std::fs::write(&part, bytes)?;
            std::fs::rename(&part, self.dir.join(format!("{key}.bin")))?;
            let entry = DiskEntry { hash: hash.to_owned(), size: bytes.len() as u64 };
            std::fs::write(self.dir.join(format!("{key}.json")), serde_json::to_vec(&entry)?)
        };
        if let Err(error) = write() {
            tracing::debug!(%error, "attachment disk cache: write failed");
            return;
        }
        self.prune();
    }

    fn prune(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut blobs: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "bin"))
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), e.path()))
            })
            .collect();
        let mut total: u64 = blobs.iter().map(|(_, len, _)| len).sum();
        blobs.sort_by_key(|(at, _, _)| *at);
        for (_, len, path) in blobs {
            if total <= self.budget {
                break;
            }
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("json"));
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailer_round_trips() {
        let paths = vec!["/tmp/a.png".to_owned(), pending_ref("u1", "b.png")];
        let text = with_attachments("look", &paths);
        let parsed = parse_user_message(&text);
        assert_eq!(parsed.text, "look");
        assert_eq!(parsed.images.len(), 2);
        assert_eq!(parsed.images[1].name, "b.png");
        assert_eq!(parse_pending_ref(&paths[1]), Some(("u1", "b.png")));
        let only = with_attachments("", &paths[..1]);
        assert_eq!(parse_user_message(&only).text, "");
        assert_eq!(queue_visible_text(&only, &paths[..1]), ATTACHMENT_ONLY_TEXT);
        let files = format!(
            "{FILE_ATTACHMENT_ONLY_TEXT}\n\n{ATTACHMENT_MARKER}\n- /tmp/ab12cd34-notes.zip"
        );
        assert_eq!(parse_user_message(&files).text, "");
    }

    #[test]
    fn files_only_sends_say_files_not_images() {
        let pdf = vec![pending_ref("u1", "report.pdf")];
        let sent = with_attachments("", &pdf);
        assert!(sent.starts_with(FILE_ATTACHMENT_ONLY_TEXT), "{sent}");
        // The trailer is unchanged, so it still parses back to a bare file.
        assert!(sent.contains(ATTACHMENT_MARKER));
        let parsed = parse_user_message(&sent);
        assert_eq!(parsed.text, "");
        assert_eq!(parsed.images[0].name, "report.pdf");
        assert_eq!(queue_visible_text(&sent, &pdf), FILE_ATTACHMENT_ONLY_TEXT);
    }

    #[test]
    fn one_file_among_pictures_says_files() {
        let mixed = vec!["/a/cat.png".to_owned(), "/a/notes.zip".to_owned()];
        assert_eq!(attachment_only_text(&mixed), FILE_ATTACHMENT_ONLY_TEXT);
        let pictures = vec!["/a/cat.PNG".to_owned(), pending_ref("u2", "b.jpeg")];
        assert_eq!(attachment_only_text(&pictures), ATTACHMENT_ONLY_TEXT);
        assert!(!is_image_path("/a/upload"));
        assert!(!is_image_path("/a/.png"));
        assert!(!is_image_path("/a/clip.ogg"));
        assert!(is_image_path("C:\\a\\x.webp"));
        // The user's own text always wins over the placeholder.
        assert!(with_attachments("look", &mixed).starts_with("look\n\n"));
    }

    #[test]
    fn appshot_context_stays_hidden() {
        let text = format!(
            "Compare.{APPSHOT_MARKER}\n<appshot app=\"Notes\" window-title=\"Plan\" image=\"/a.png\">SECRET</appshot>"
        );
        let full = with_attachments(&text, &["/a.png".to_owned()]);
        let parsed = parse_user_message(&full);
        assert_eq!(parsed.text, "Compare.");
        assert_eq!(parsed.images[0].appshot.as_ref().unwrap().app_name, "Notes");
        assert!(!parsed.text.contains("SECRET"));
    }

    #[test]
    fn cache_evicts_oldest_over_budget() {
        let cache = AttachmentCache::new(10);
        cache.put("d", "a", Arc::new(vec![0; 6]));
        cache.put("d", "b", Arc::new(vec![0; 6]));
        assert!(cache.get("d", "a").is_none());
        assert!(cache.get("d", "b").is_some());
    }

    #[test]
    fn the_disk_cache_keeps_bytes_by_device_and_path_and_evicts_the_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let disk = DiskAttachments::new(dir.path().join("cache"), 1000);
        assert!(disk.get("mac", "/a.png").is_none());
        disk.put("mac", "/a.png", "h1", &[1; 200]);
        let (hash, bytes) = disk.get("mac", "/a.png").unwrap();
        assert_eq!((hash.as_str(), bytes.len()), ("h1", 200));
        assert!(disk.get("pc", "/a.png").is_none());
        disk.put("mac", "/a.png", "h2", &[2; 100]);
        assert_eq!(disk.get("mac", "/a.png").unwrap().0, "h2");
        disk.put("mac", "/big.png", "h3", &[3; 251]);
        assert!(disk.get("mac", "/big.png").is_none());
        let first = dir.path().join("cache").join(format!("{}.bin", DiskAttachments::key("mac", "/a.png")));
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&first).unwrap().set_modified(old).unwrap();
        for name in ["/b.png", "/c.png", "/d.png"] {
            disk.put("mac", name, "h", &[4; 250]);
        }
        assert!(disk.get("mac", "/b.png").is_some());
        let first_again = std::fs::File::options().write(true).open(&first).unwrap();
        first_again.set_modified(old).unwrap();
        disk.put("mac", "/f.png", "h", &[5; 250]);
        assert!(disk.get("mac", "/a.png").is_none());
        assert!(disk.get("mac", "/b.png").is_some());
        assert!(disk.get("mac", "/f.png").is_some());
    }
}
