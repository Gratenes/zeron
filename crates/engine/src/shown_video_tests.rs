use super::*;
use base64::Engine as _;

fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn fake_mp4(moov_first: bool) -> Vec<u8> {
    let ftyp = atom(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let moov = atom(b"moov", &[7; 40]);
    let mdat = atom(b"mdat", &[1; 4000]);
    let mut out = ftyp;
    if moov_first {
        out.extend(moov);
        out.extend(mdat);
    } else {
        out.extend(mdat);
        out.extend(moov);
    }
    out
}

#[test]
fn containers_are_told_apart_by_their_first_bytes() {
    assert_eq!(video_signature(&fake_mp4(true)), Some(("mp4", "video/mp4")));
    let mov = atom(b"ftyp", b"qt  \0\0\0\0qt  ");
    assert_eq!(video_signature(&mov), Some(("mov", "video/quicktime")));
    let webm = [&[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x84][..], b"webm"].concat();
    assert_eq!(video_signature(&webm), Some(("webm", "video/webm")));
    let mkv = [&[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x88][..], b"matroska"].concat();
    assert_eq!(video_signature(&mkv), None, "only WebM of the Matroska family");
    assert_eq!(video_signature(b"\x89PNG\r\n\x1a\n0000"), None);
    assert!(is_video_name("Clip.MP4") && is_video_name("a.webm") && !is_video_name("a.gif"));
}

#[test]
fn moov_position_is_read_from_the_top_level_atoms() {
    let mut first = std::io::Cursor::new(fake_mp4(true));
    let mut last = std::io::Cursor::new(fake_mp4(false));
    assert_eq!(moov_first(&mut first), Some(true));
    assert_eq!(moov_first(&mut last), Some(false));
    let mut garbage = std::io::Cursor::new(vec![0u8, 0, 0, 3, b'x', b'x', b'x', b'x', 0, 0]);
    assert_eq!(moov_first(&mut garbage), None);
}

#[test]
fn probe_output_is_parsed() {
    let probe = parse_probe(
        br#"{"streams":[{"width":1920,"height":1080}],"format":{"duration":"12.345600"}}"#,
    )
    .unwrap();
    assert_eq!(
        probe,
        Probe {
            duration_ms: Some(12_346),
            width: Some(1920),
            height: Some(1080)
        }
    );
    let empty = parse_probe(br#"{"streams":[],"format":{"duration":"N/A"}}"#).unwrap();
    assert_eq!(empty, Probe::default());
}

#[test]
fn a_copy_without_ffmpeg_gets_a_placeholder_poster() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("clip.mp4");
    std::fs::write(&source, fake_mp4(false)).unwrap();
    let store = tmp.path().join("store");
    let shown = store_shown_video(&store, "img:abc", "clip.mp4", &source, false, None).unwrap();
    assert_eq!(shown.prepared, "copied");
    assert!(!shown.ffmpeg);
    assert_eq!(shown.video.mime_type, "video/mp4");
    assert_eq!(shown.video.bytes, fake_mp4(false).len() as u64);
    assert!(shown.video.path.ends_with("img_abc-video.mp4"));
    assert_eq!(std::fs::read(&shown.video.path).unwrap(), fake_mp4(false));
    assert_eq!(shown.poster.mime_type, "image/png");
    assert_eq!(shown.poster.name, "clip.png");
    let poster = std::fs::read(&shown.poster.path).unwrap();
    assert!(poster.starts_with(b"\x89PNG"));
    let decoded = image::load_from_memory(&poster).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (640, 360));
}

#[test]
fn refusals_name_the_problem() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let png = tmp.path().join("x.mp4");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\n000000000").unwrap();
    let err = store_shown_video(&store, "a", "x.mp4", &png, false, None).unwrap_err();
    assert!(err.to_string().contains("not an MP4, MOV, or WebM"), "{err}");
    let clip = tmp.path().join("c.mp4");
    std::fs::write(&clip, fake_mp4(true)).unwrap();
    let err = store_shown_video(&store, "a", "c.mp4", &clip, true, None).unwrap_err();
    assert!(err.to_string().contains("needs ffmpeg"), "{err}");
    let huge = tmp.path().join("huge.mp4");
    let file = std::fs::File::create(&huge).unwrap();
    use std::io::Write as _;
    (&file).write_all(&fake_mp4(true)).unwrap();
    file.set_len(VIDEO_MAX_BYTES + 1).unwrap();
    let err = store_shown_video(&store, "a", "huge.mp4", &huge, false, None).unwrap_err();
    assert!(err.to_string().contains("transcode: true"), "{err}");
    assert!(
        std::fs::read_dir(&store).map_or(true, |d| d.count() == 0),
        "nothing is left behind"
    );
}

#[test]
fn ranges_are_bounded_and_jailed() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    std::fs::create_dir_all(&store).unwrap();
    let body: Vec<u8> = (0..(VIDEO_RANGE_MAX_BYTES as usize * 2 + 10))
        .map(|i| (i % 251) as u8)
        .collect();
    let video = store.join("img_abc-video.mp4");
    std::fs::write(&video, &body).unwrap();
    let path = video.to_string_lossy().into_owned();

    let first = read_video_range(&store, &path, 0, 10 * VIDEO_RANGE_MAX_BYTES).unwrap();
    let data = base64::engine::general_purpose::STANDARD
        .decode(&first.data)
        .unwrap();
    assert_eq!(data.len() as u64, VIDEO_RANGE_MAX_BYTES, "capped per call");
    assert_eq!(first.size, body.len() as u64);
    assert!(!first.done);
    assert_eq!(first.mime_type, "video/mp4");

    let tail = read_video_range(&store, &path, body.len() as u64 - 4, 100).unwrap();
    let data = base64::engine::general_purpose::STANDARD
        .decode(&tail.data)
        .unwrap();
    assert_eq!(data, body[body.len() - 4..]);
    assert!(tail.done);

    let past = read_video_range(&store, &path, u64::MAX, 100).unwrap();
    assert!(past.data.is_empty() && past.done && past.offset == body.len() as u64);

    let outside = tmp.path().join("img_x-video.mp4");
    std::fs::write(&outside, b"secret").unwrap();
    for bad in [
        outside.to_string_lossy().into_owned(),
        store.join("../img_x-video.mp4").to_string_lossy().into_owned(),
        store.join("notes.txt").to_string_lossy().into_owned(),
        store.join("img_abc-image.png").to_string_lossy().into_owned(),
    ] {
        assert!(read_video_range(&store, &bad, 0, 10).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, store.join("img_link-video.mp4")).unwrap();
        let link = store.join("img_link-video.mp4").to_string_lossy().into_owned();
        assert!(read_video_range(&store, &link, 0, 10).is_err());
    }
}

#[test]
fn with_ffmpeg_a_late_moov_clip_is_made_faststart_and_gets_a_real_poster() {
    let Some(tools) = Ffmpeg::find() else {
        eprintln!("ffmpeg not installed; skipped");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("late.mp4");
    let made = Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc=size=320x240:rate=10:duration=2")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&source)
        .status()
        .unwrap();
    assert!(made.success());
    let mut file = std::fs::File::open(&source).unwrap();
    assert_eq!(moov_first(&mut file), Some(false), "ffmpeg writes moov last by default");

    let store = tmp.path().join("store");
    let shown = store_shown_video(&store, "img:v1", "late.mp4", &source, false, Some(&tools)).unwrap();
    assert_eq!(shown.prepared, "faststart");
    let mut stored = std::fs::File::open(&shown.video.path).unwrap();
    assert_eq!(moov_first(&mut stored), Some(true));
    assert_eq!((shown.video.width, shown.video.height), (Some(320), Some(240)));
    let duration = shown.video.duration_ms.unwrap();
    assert!((1900..=2100).contains(&duration), "{duration}");
    assert_eq!(shown.poster.mime_type, "image/jpeg");
    let poster = image::open(&shown.poster.path).unwrap();
    assert_eq!((poster.width(), poster.height()), (320, 240));

    let transcoded =
        store_shown_video(&store, "img:v2", "late.mp4", &source, true, Some(&tools)).unwrap();
    assert_eq!(transcoded.prepared, "transcoded");
    assert!(transcoded.video.path.ends_with("img_v2-video.mp4"));
    assert_eq!(transcoded.video.height, Some(240), "never upscaled past the source");
}
