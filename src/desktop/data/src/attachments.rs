use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

/// An image's format, as the wire protocol names it. The GPUI app wrapped
/// these bytes in `gpui::Image`; the data crate carries them plainly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

impl ImageFormat {
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
        }
    }

    pub fn from_mime_type(mime: &str) -> Option<Self> {
        match mime {
            "image/png" => Some(Self::Png),
            "image/jpeg" => Some(Self::Jpeg),
            "image/gif" => Some(Self::Gif),
            "image/webp" => Some(Self::Webp),
            "image/bmp" => Some(Self::Bmp),
            _ => None,
        }
    }
}

/// An attachment's pixels: plain bytes plus the format tag. The UI crate
/// turns these into whatever its framework renders. `id` numbers each
/// image as the GPUI app's `gpui::Image` used to, so a mock's `Picture`
/// keys stay stable.
#[derive(Clone, Debug, Eq)]
pub struct Image {
    pub id: u64,
    pub format: ImageFormat,
    pub bytes: Vec<u8>,
}

impl PartialEq for Image {
    /// Two images match on their pixels and format, never on the `id` that
    /// merely numbers them: `gpui::Image` compared the same way.
    fn eq(&self, other: &Self) -> bool {
        self.format == other.format && self.bytes == other.bytes
    }
}

impl Image {
    /// The image decoded to straight RGBA, at most `edge` pixels on its
    /// longer side, for a view to draw; `None` when its bytes do not decode.
    pub fn rgba(&self, edge: u32) -> Option<(u32, u32, Vec<u8>)> {
        self.rgba_with_size(edge)
            .map(|(w, h, rgba, _, _)| (w, h, rgba))
    }

    /// Like [`Self::rgba`], also returning the image's original pixel dimensions
    /// `(original_width, original_height)` before downscaling.
    pub fn rgba_with_size(&self, edge: u32) -> Option<(u32, u32, Vec<u8>, u32, u32)> {
        let decoded = ::image::load_from_memory(&self.bytes).ok()?;
        let (orig_w, orig_h) = (decoded.width(), decoded.height());
        let decoded = if orig_w.max(orig_h) > edge {
            decoded.thumbnail(edge, edge)
        } else {
            decoded
        };
        let rgba = decoded.to_rgba8();
        Some((rgba.width(), rgba.height(), rgba.into_raw(), orig_w, orig_h))
    }

    pub fn from_bytes(format: ImageFormat, bytes: Vec<u8>) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            format,
            bytes,
        }
    }
}

// Bound local reads and previews; the server enforces the turn's provider limits.
const READ_LIMIT: usize = 40 * 1024 * 1024;
const IMAGE_BYTES: usize = 15 * 1024 * 1024 / 2;
const PREVIEW_EDGE: u32 = 1568;
// The API allows 8000 px a side, or 2000 px once a message carries more than 20 images.
pub const MANY_IMAGES: usize = 20;
const SINGLE_EDGE: u32 = 8000;
const MANY_EDGE: u32 = 2000;

// OpenAI's inline audio cap: 50 MiB for the data URL, prefix and base64 included.
const AUDIO_BYTES: usize = (50 * 1024 * 1024 - 64) / 4 * 3;

/// The audio type a file's extension names, for the recordings a model can
/// hear (wav, mp3, m4a, webm, ogg). The server decides whether the thread's
/// model hears them, and refuses the send in words when it does not.
pub fn audio_mime(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => Some("audio/wav"),
        "mp3" => Some("audio/mpeg"),
        "m4a" => Some("audio/mp4"),
        "webm" => Some("audio/webm"),
        "ogg" => Some("audio/ogg"),
        _ => None,
    }
}

/// The video type a file's extension names, for videos a model reads in
/// pieces (mp4, mov, m4v, mkv, avi). Never read here: the server reads the
/// frames and sound the model asks for, from this path, with ffmpeg.
pub fn video_mime(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "m4v" => Some("video/x-m4v"),
        "mkv" => Some("video/x-matroska"),
        "avi" => Some("video/x-msvideo"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asset {
    Path {
        path: PathBuf,
        directory: bool,
    },
    Image {
        name: String,
        image: Arc<Image>,
    },
    /// A video, sent by its path for a model that reads video.
    Video {
        name: String,
        mime: String,
        path: PathBuf,
        size: u64,
    },
    /// A recording, sent inline like an image for a model that hears audio.
    Audio {
        name: String,
        mime: String,
        bytes: Arc<Vec<u8>>,
    },
}

impl Asset {
    pub fn name(&self) -> String {
        match self {
            Self::Path { path, .. } => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into(),
            Self::Image { name, .. } | Self::Audio { name, .. } | Self::Video { name, .. } => {
                name.clone()
            }
        }
    }

    pub fn local(path: PathBuf, many: bool) -> Result<Self, String> {
        let meta = path
            .metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(mime) = video_mime(&path).filter(|_| meta.is_file()) {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let path = std::path::absolute(&path).unwrap_or(path);
            return Ok(Self::Video {
                name,
                mime: mime.to_owned(),
                path,
                size: meta.len(),
            });
        }
        if let Some(mime) = audio_mime(&path).filter(|_| meta.is_file()) {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .and_then(|file| file.take((AUDIO_BYTES + 1) as u64).read_to_end(&mut bytes))
                .map_err(|e| format!("{name}: {e}"))?;
            if bytes.is_empty() || bytes.len() > AUDIO_BYTES {
                return Err(format!(
                    "{name} is empty or exceeds the 50 MB encoded limit for a recording."
                ));
            }
            return Ok(Self::Audio {
                name,
                mime: mime.to_owned(),
                bytes: Arc::new(bytes),
            });
        }
        let format = Self::image_format(&path).filter(|_| meta.is_file());
        let Some(format) = format else {
            return Ok(Self::Path {
                path,
                directory: meta.is_dir(),
            });
        };
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| file.take((READ_LIMIT + 1) as u64).read_to_end(&mut bytes))
            .map_err(|e| format!("{name}: {e}"))?;
        Self::image(name, Image::from_bytes(format, bytes), many)
    }

    /// The image format a path's extension claims, before the read confirms it is a file.
    pub fn image_format(path: &Path) -> Option<ImageFormat> {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "gif" => Some(ImageFormat::Gif),
            "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
            "png" => Some(ImageFormat::Png),
            "webp" => Some(ImageFormat::Webp),
            _ => None,
        }
    }

    pub fn image(mut name: String, mut image: Image, many: bool) -> Result<Self, String> {
        if image.bytes.is_empty() || image.bytes.len() > READ_LIMIT {
            return Err(format!(
                "{name} is empty or exceeds the 40 MB image read limit."
            ));
        }
        let mut reader = ::image::ImageReader::new(Cursor::new(&image.bytes))
            .with_guessed_format()
            .map_err(|e| format!("{name}: {e}"))?;
        let mut limits = ::image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        reader.limits(limits);
        let decoded = reader.decode().map_err(|e| format!("{name}: {e}"))?;
        let supported = matches!(
            image.format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Webp
        ) && ::image::guess_format(&image.bytes)
            .ok()
            .and_then(|format| ImageFormat::from_mime_type(format.to_mime_type()))
            == Some(image.format);
        if !supported
            || image.bytes.len() > IMAGE_BYTES
            || decoded.width().max(decoded.height()) > if many { MANY_EDGE } else { SINGLE_EDGE }
        {
            let mut bytes = Cursor::new(Vec::new());
            let resized = decoded.thumbnail(PREVIEW_EDGE, PREVIEW_EDGE);
            resized
                .write_to(&mut bytes, ::image::ImageFormat::Png)
                .map_err(|e| format!("{name}: {e}"))?;
            name = Path::new(&name)
                .with_extension("png")
                .to_string_lossy()
                .into_owned();
            image = Image::from_bytes(ImageFormat::Png, bytes.into_inner());
        }
        Ok(Self::Image {
            name,
            image: Arc::new(image),
        })
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    pub assets: Vec<Asset>,
    pub once: Option<String>,
    /// Its place in the queue rather than for now: the conditions it waits on,
    /// or the instant it goes out (`thread.turn.start`'s `queue` and
    /// `scheduledFor`). `None` sends at once. Boxed so a draft stays small.
    pub queue: Option<Box<crate::model::QueueSend>>,
}

impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}
impl From<&str> for Prompt {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Prompt {
    pub fn wire(&self) -> Value {
        let mut text = self.text.trim().to_owned();
        let mut images = vec![];
        let mut recordings = vec![];
        for asset in &self.assets {
            match asset {
                Asset::Path { path, directory } => {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    let icon = if *directory { "📁" } else { "📄" };
                    let name = asset.name().replace(['\r', '\n'], " ").replace(']', "\\]");
                    let path = path
                        .to_string_lossy()
                        .replace('>', "%3E")
                        .replace('<', "%3C")
                        .replace('\r', "%0D")
                        .replace('\n', "%0A");
                    text.push_str(&format!("[{icon} {name}](<{path}>)"));
                }
                Asset::Image { name, image } => {
                    let mime = image.format.mime_type();
                    images.push(json!({
                        "type": "image", "name": name, "mimeType": mime,
                        "sizeBytes": image.bytes.len(),
                        "dataUrl": format!("data:{mime};base64,{}", STANDARD.encode(&image.bytes)),
                    }));
                }
                Asset::Video {
                    name,
                    mime,
                    path,
                    size,
                } => {
                    recordings.push(json!({
                        "type": "video", "name": name, "mimeType": mime,
                        "sizeBytes": size, "path": path.to_string_lossy(),
                    }));
                }
                Asset::Audio { name, mime, bytes } => {
                    recordings.push(json!({
                        "type": "audio", "name": name, "mimeType": mime,
                        "sizeBytes": bytes.len(),
                        "dataUrl": format!("data:{mime};base64,{}", STANDARD.encode(bytes.as_slice())),
                    }));
                }
            }
        }
        // The turn command requires text, even for an image- or recording-only draft.
        if text.is_empty() && !(images.is_empty() && recordings.is_empty()) {
            text = (1..=images.len())
                .map(|i| format!("[Image #{i}]"))
                .chain(
                    recordings
                        .iter()
                        .filter_map(|r| r["name"].as_str().map(str::to_owned)),
                )
                .collect::<Vec<_>>()
                .join(" ");
        }
        let mut message = json!({"text": text});
        images.extend(recordings);
        if !images.is_empty() {
            message["attachments"] = images.into();
        }
        message
    }
}

pub fn file_chips(text: &str) -> (String, Vec<(String, String)>) {
    static PATH: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\[((?:📄|📁) (?:\\\]|[^\]\n])+)\]\((?:<([^>\n]*)>|([^\s)]*))\)")
            .unwrap()
    });
    let mut chips = vec![];
    let body = PATH.replace_all(text, |cap: &regex::Captures| {
        let path = cap.get(2).or_else(|| cap.get(3)).unwrap().as_str();
        chips.push((cap[1].replace("\\]", "]"), path.to_owned()));
        ""
    });
    (body.trim().to_owned(), chips)
}

pub fn limit(assets: &[Asset]) -> Result<(), &'static str> {
    let mut count = 0;
    let mut bytes = 0;
    for asset in assets {
        if let Asset::Image { image, .. } = asset {
            count += 1;
            bytes += image.bytes.len().div_ceil(3) * 4 + "data:image/jpeg;base64,".len();
        }
    }
    if count > 100 {
        Err("A message can carry at most 100 images.")
    } else if bytes > 30 * 1024 * 1024 {
        Err("These images exceed the 30 MB encoded limit for one message.")
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub enum Picture {
    Stored(String),
    Reply { thread: usize, path: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    pub name: String,
    pub source: Picture,
}

pub fn decode(value: &Value) -> Result<Arc<Image>, String> {
    let bad = || "The server did not return a supported image.".to_owned();
    let mime = value["mimeType"].as_str().ok_or_else(bad)?;
    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        _ => return Err(bad()),
    };
    let data = value["dataUrl"].as_str().ok_or_else(bad)?;
    let (header, encoded) = data.split_once(',').ok_or_else(bad)?;
    if header != format!("data:{mime};base64") || encoded.len() > READ_LIMIT.div_ceil(3) * 4 {
        return Err(bad());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
    if ::image::guess_format(&bytes)
        .ok()
        .map(|format| format.to_mime_type())
        != Some(mime)
    {
        return Err(bad());
    }
    Ok(Arc::new(Image::from_bytes(format, bytes)))
}

/// A recording's audio type and bytes.
pub type Recording = (String, Arc<Vec<u8>>);

/// A stored recording as `attachment.read` returns it: its audio type and bytes.
pub fn decode_audio(value: &Value) -> Result<Recording, String> {
    let bad = || "The server did not return a supported recording.".to_owned();
    let mime = value["mimeType"].as_str().ok_or_else(bad)?;
    if !matches!(
        mime,
        "audio/wav" | "audio/mpeg" | "audio/mp4" | "audio/webm" | "audio/ogg"
    ) {
        return Err(bad());
    }
    let data = value["dataUrl"].as_str().ok_or_else(bad)?;
    let (header, encoded) = data.split_once(',').ok_or_else(bad)?;
    if header != format!("data:{mime};base64") || encoded.len() > AUDIO_BYTES.div_ceil(3) * 4 {
        return Err(bad());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
    Ok((mime.to_owned(), Arc::new(bytes)))
}

/// The videos a message carries, by name and path, to attach again when a
/// queued message is taken to edit.
pub fn user_videos(message: &Value) -> Vec<(String, PathBuf)> {
    message["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "video")
        .filter_map(|item| {
            Some((
                item["name"].as_str().unwrap_or("Video").to_owned(),
                PathBuf::from(item["path"].as_str()?),
            ))
        })
        .collect()
}

/// The recordings a message carries, by attachment id and name.
pub fn user_recordings(message: &Value) -> Vec<Thumbnail> {
    message["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "audio")
        .filter_map(|item| {
            Some(Thumbnail {
                source: Picture::Stored(item["id"].as_str()?.to_owned()),
                name: item["name"].as_str().unwrap_or("Recording").to_owned(),
            })
        })
        .collect()
}

/// A sent message's text with a `♪ name` line per recording, so the
/// transcript says what the model heard (recordings are named, never drawn).
pub fn with_recordings(message: &Value, text: String) -> String {
    let names: Vec<String> = user_recordings(message)
        .into_iter()
        .map(|recording| format!("♪ {}", recording.name))
        .chain(
            user_videos(message)
                .into_iter()
                .map(|(name, _)| format!("▶ {name}")),
        )
        .collect();
    if names.is_empty() {
        return text;
    }
    if text.is_empty() {
        names.join("\n")
    } else {
        format!("{text}\n\n{}", names.join("\n"))
    }
}

pub fn user_images(message: &Value, text: &str) -> (String, Vec<Thumbnail>) {
    static REF: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"!?\[([^\]]*)\]\(moxen-context://v1/image/([^)]+)\)").unwrap()
    });
    let mut images = vec![];
    let mut push = |id: &str, name: &str| {
        let source = Picture::Stored(id.to_owned());
        if !images
            .iter()
            .any(|image: &Thumbnail| image.source == source)
        {
            images.push(Thumbnail {
                source,
                name: if name.is_empty() { "Image" } else { name }.to_owned(),
            });
        }
    };
    let cleaned = REF.replace_all(text, |cap: &regex::Captures| {
        if let Some(record) = message["context"]["records"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|record| record["contextId"].as_str() == Some(&cap[2]))
            && let Some(id) = record["attachmentId"].as_str()
        {
            push(id, record["name"].as_str().unwrap_or(&cap[1]));
            return String::new();
        }
        cap[0].to_owned()
    });
    for item in message["attachments"].as_array().into_iter().flatten() {
        if item["type"] == "image"
            && let Some(id) = item["id"].as_str()
        {
            push(id, item["name"].as_str().unwrap_or("Image"));
        }
    }
    (cleaned.trim().to_owned(), images)
}

pub enum ReplyBlock<'a> {
    Text(String),
    Image { label: &'a str, path: &'a str },
}

pub fn reply_blocks(text: &str) -> Vec<ReplyBlock<'_>> {
    static IMAGE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^!\[([^\]]*)\]\((?:<([^>]+)>|([^\s)]+))\)$").unwrap());
    let mut blocks = vec![];
    let mut lines = vec![];
    let mut fence = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(marker) = ["```", "~~~"]
            .into_iter()
            .find(|marker| trimmed.starts_with(marker))
        {
            if fence == Some(marker) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            }
        } else if fence.is_none()
            && let Some(cap) = IMAGE.captures(trimmed)
        {
            let path = cap.get(2).or_else(|| cap.get(3)).unwrap().as_str();
            // Only local references; never fetch an address supplied in a reply.
            if !path.contains("://")
                && !path.starts_with("//")
                && (!path.contains(':') || path.as_bytes().get(1) == Some(&b':'))
            {
                if !lines.is_empty() {
                    blocks.push(ReplyBlock::Text(std::mem::take(&mut lines).join("\n")));
                }
                blocks.push(ReplyBlock::Image {
                    path,
                    label: cap.get(1).unwrap().as_str(),
                });
                continue;
            }
        }
        lines.push(line);
    }
    if !lines.is_empty() {
        blocks.push(ReplyBlock::Text(lines.join("\n")));
    }
    blocks
}

#[cfg(test)]
pub const SAMPLE: &str = concat!(
    "data:image/png;base64,",
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jv2sAAAAASUVORK5CYII="
);

/// Encodes straight RGBA as PNG, for tests that need a real picture.
#[doc(hidden)]
pub fn encode_png_for_tests(
    width: u32,
    height: u32,
    rgba: &[u8],
    out: &mut std::io::Cursor<Vec<u8>>,
) {
    ::image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .expect("rgba of the size given")
        .write_to(out, ::image::ImageFormat::Png)
        .expect("png");
}

#[cfg(test)]
mod tests {
    use super::{
        Asset, Image, ImageFormat, Picture, Prompt, ReplyBlock, SAMPLE, decode, decode_audio,
        limit, reply_blocks, user_images, user_recordings, user_videos, with_recordings,
    };
    use serde_json::json;
    use std::{io::Cursor, path::PathBuf, sync::Arc};

    #[test]
    fn uploads_a_native_path_as_text_but_never_as_file_bytes() {
        let path = PathBuf::from("fixture").join("name with spaces.txt");
        let message = Prompt {
            text: "Inspect".into(),
            assets: vec![Asset::Path {
                path: path.clone(),
                directory: false,
            }],
            once: None,
            queue: None,
        }
        .wire();
        assert_eq!(
            message,
            json!({"text":format!("Inspect [📄 name with spaces.txt](<{}>)", path.display())})
        );
        let (body, chips) = super::file_chips(message["text"].as_str().unwrap());
        assert_eq!(body, "Inspect");
        assert_eq!(
            chips,
            [(
                "📄 name with spaces.txt".into(),
                path.to_string_lossy().into_owned()
            )]
        );
    }

    #[test]
    fn aggregate_image_limits_count_encoded_bytes_and_images() {
        let image = decode(&json!({"mimeType":"image/png","dataUrl":SAMPLE})).unwrap();
        let small = Asset::Image {
            name: "sample.png".into(),
            image,
        };
        assert!(limit(&vec![small.clone(); 100]).is_ok());
        assert!(limit(&vec![small; 101]).is_err());
        let large = Asset::Image {
            name: "large.png".into(),
            image: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                vec![0; 7 * 1024 * 1024],
            )),
        };
        assert!(limit(&vec![large.clone(); 3]).is_ok());
        assert!(limit(&vec![large; 4]).is_err());
    }

    #[test]
    fn converts_platform_bitmap_and_shrinks_it_for_large_image_sets() {
        let mut bytes = Cursor::new(vec![]);
        image::RgbImage::new(2001, 10)
            .write_to(&mut bytes, image::ImageFormat::Bmp)
            .unwrap();
        let Asset::Image { name, image } = Asset::image(
            "clipboard.bmp".into(),
            Image::from_bytes(ImageFormat::Bmp, bytes.into_inner()),
            false,
        )
        .unwrap() else {
            panic!("expected an image")
        };
        assert_eq!(name, "clipboard.png");
        assert_eq!(image.format, ImageFormat::Png);
        assert_eq!(image::load_from_memory(&image.bytes).unwrap().width(), 1568);
        assert!(
            Asset::image(
                "bad.png".into(),
                Image::from_bytes(ImageFormat::Png, vec![1, 2]),
                false,
            )
            .is_err()
        );
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(vec![]);
        image::RgbImage::new(width, height)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let bytes = bytes.into_inner();
        assert!(bytes.len() <= super::IMAGE_BYTES);
        bytes
    }

    fn attached(name: &str, width: u32, height: u32, many: bool) -> Asset {
        Asset::image(
            name.into(),
            Image::from_bytes(ImageFormat::Png, png_bytes(width, height)),
            many,
        )
        .unwrap()
    }

    #[test]
    fn keeps_images_up_to_8000_px_alone_and_shrinks_past_2000_px_in_large_sets() {
        // 3000 px survives alone but is shrunk once the message holds many images.
        let Asset::Image { name, image } = attached("photo.png", 3000, 10, false) else {
            panic!("expected an image")
        };
        assert_eq!(name, "photo.png");
        assert_eq!(image.bytes, png_bytes(3000, 10));
        let Asset::Image { image, .. } = attached("photo.png", 3000, 10, true) else {
            panic!("expected an image")
        };
        assert_eq!(image::load_from_memory(&image.bytes).unwrap().width(), 1568);
        // 9000 px is shrunk either way; the edges themselves are kept.
        let Asset::Image { image, .. } = attached("wide.png", 9000, 300, false) else {
            panic!("expected an image")
        };
        assert_eq!(image::load_from_memory(&image.bytes).unwrap().width(), 1568);
        let Asset::Image { image, .. } = attached("wide.png", 9000, 300, true) else {
            panic!("expected an image")
        };
        assert_eq!(image::load_from_memory(&image.bytes).unwrap().width(), 1568);
        let Asset::Image { name, image } = attached("edge.png", 8000, 10, false) else {
            panic!("expected an image")
        };
        assert_eq!(name, "edge.png");
        assert_eq!(image.bytes, png_bytes(8000, 10));
        let Asset::Image { name, image } = attached("edge.png", 2000, 10, true) else {
            panic!("expected an image")
        };
        assert_eq!(name, "edge.png");
        assert_eq!(image.bytes, png_bytes(2000, 10));
    }

    #[test]
    fn refuses_inconsistent_attachment_data_urls_and_merges_legacy_references() {
        assert!(decode(&json!({"mimeType":"image/png","dataUrl":SAMPLE})).is_ok());
        for (mime, data) in [
            ("image/gif", SAMPLE),
            ("image/png", "data:image/png;base64,YWJj"),
            ("image/png", "data:image/png;base64,!!!"),
        ] {
            assert!(decode(&json!({"mimeType":mime,"dataUrl":data})).is_err());
        }
        let (text, images) = user_images(
            &json!({
              "context":{"records":[{"contextId":"legacy","attachmentId":"id-1","name":"legacy.png"}]},
              "attachments":[{"type":"image","id":"id-1"},{"type":"image","id":"id-2","name":"inline.png"}]
            }),
            "See ![image](moxen-context://v1/image/legacy)",
        );
        assert_eq!(text, "See");
        assert_eq!(
            images
                .iter()
                .map(|image| (&image.name, &image.source))
                .collect::<Vec<_>>(),
            [
                (&"legacy.png".to_owned(), &Picture::Stored("id-1".into())),
                (&"inline.png".to_owned(), &Picture::Stored("id-2".into()))
            ]
        );
    }

    #[test]
    fn extracts_only_standalone_local_reply_images_outside_code_fences() {
        let blocks = reply_blocks(
            "Before\n```md\n![Example](fake.png)\n```\n![Remote](https://example.test/image.png)\n![Crop](<with spaces.png>)\nAfter",
        );
        assert!(
            matches!(&blocks[..], [ReplyBlock::Text(before), ReplyBlock::Image { label: "Crop", path: "with spaces.png" }, ReplyBlock::Text(after)]
            if before.contains("fake.png") && before.contains("https://") && after == "After")
        );
    }

    #[test]
    fn a_recording_attaches_inline_as_audio_and_counts_against_no_image_limit() {
        let dir = std::env::temp_dir().join(format!("moxen-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("standup.MP3");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        let asset = Asset::local(path, false).unwrap();
        assert!(
            matches!(&asset, Asset::Audio { name, mime, bytes } if name == "standup.MP3" && mime == "audio/mpeg" && bytes.as_slice() == [1, 2, 3])
        );
        assert!(limit(std::slice::from_ref(&asset)).is_ok());
        let wire = Prompt {
            assets: vec![asset],
            ..Prompt::default()
        }
        .wire();
        // A recording-only draft still has text: the recording's name.
        assert_eq!(wire["text"], "standup.MP3");
        assert_eq!(
            wire["attachments"][0],
            json!({"type": "audio", "name": "standup.MP3", "mimeType": "audio/mpeg", "sizeBytes": 3, "dataUrl": "data:audio/mpeg;base64,AQID"})
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_stored_recording_is_read_back_named_and_never_drawn() {
        let (mime, bytes) = decode_audio(
            &json!({"mimeType": "audio/wav", "dataUrl": "data:audio/wav;base64,AQID"}),
        )
        .unwrap();
        assert_eq!(
            (mime.as_str(), bytes.as_slice()),
            ("audio/wav", &[1u8, 2, 3][..])
        );
        assert!(
            decode_audio(
                &json!({"mimeType": "audio/flac", "dataUrl": "data:audio/flac;base64,AQID"})
            )
            .is_err()
        );
        assert!(
            decode_audio(
                &json!({"mimeType": "audio/wav", "dataUrl": "data:audio/mpeg;base64,AQID"})
            )
            .is_err()
        );
        let message = json!({"attachments": [{"type": "image", "id": "i1", "name": "a.png"}, {"type": "audio", "id": "r1", "name": "call.mp3"}]});
        assert_eq!(user_images(&message, "listen").1.len(), 1);
        let recordings = user_recordings(&message);
        assert_eq!(recordings.len(), 1);
        assert_eq!(recordings[0].source, Picture::Stored("r1".into()));
        assert_eq!(
            with_recordings(&message, "listen".into()),
            "listen\n\n♪ call.mp3"
        );
        assert_eq!(with_recordings(&json!({}), "listen".into()), "listen");
    }

    #[test]
    fn a_video_goes_by_its_path_and_is_named_never_read() {
        let dir = std::env::temp_dir().join(format!("moxen-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("checkout.MOV");
        std::fs::write(&path, [0u8; 32]).unwrap();
        let asset = Asset::local(path.clone(), false).unwrap();
        assert!(
            matches!(&asset, Asset::Video { name, mime, size, .. } if name == "checkout.MOV" && mime == "video/quicktime" && *size == 32)
        );
        let wire = Prompt {
            assets: vec![asset],
            ..Prompt::default()
        }
        .wire();
        assert_eq!(wire["text"], "checkout.MOV");
        assert_eq!(wire["attachments"][0]["type"], "video");
        assert_eq!(
            wire["attachments"][0]["path"],
            path.to_string_lossy().as_ref()
        );
        assert!(wire["attachments"][0].get("dataUrl").is_none());
        let message = json!({"attachments": [{"type": "video", "id": "v1", "name": "checkout.MOV", "path": "/v/checkout.MOV"}]});
        assert_eq!(
            user_videos(&message),
            vec![("checkout.MOV".to_owned(), PathBuf::from("/v/checkout.MOV"))]
        );
        assert_eq!(
            with_recordings(&message, "watch".into()),
            "watch\n\n▶ checkout.MOV"
        );
        assert!(user_recordings(&message).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
