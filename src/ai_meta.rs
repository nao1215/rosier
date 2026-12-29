//! The prompt an AI image generator wrote into its picture, read for the info
//! panel.
//!
//! It knows AUTOMATIC1111 and Forge (PNG text "parameters", or the Exif user
//! comment of a JPEG or WebP), SwarmUI and Fooocus (JSON in the same places),
//! InvokeAI (PNG text "invokeai_metadata"), ComfyUI (its node graph, as "prompt" in
//! PNG text, the tags of a video or the Exif of a WebP), EasyDiffusion (a PNG text
//! for each setting, or JSON in the Exif user comment) and NovelAI (PNG text
//! "Description" and "Comment", or the same in the lowest bits of the transparency).
//! The file is never written.

use std::path::Path;

/// What made a picture and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generation {
    /// Its name, as in "AUTOMATIC1111".
    pub tool: &'static str,
    pub prompt: String,
    pub negative: Option<String>,
    /// Steps, sampler, seed and the like, on one line.
    pub settings: Option<String>,
}

/// What the info panel gives a line each, by the key of its label. The name in the
/// settings differs between generators.
const LINES: [(&str, &[&str]); 5] = [
    ("info.model", &["Model", "Model hash"]),
    ("info.seed", &["Seed"]),
    ("info.steps", &["Steps"]),
    ("info.cfg", &["CFG scale", "CFG", "Scale"]),
    ("info.sampler", &["Sampler"]),
];

impl Generation {
    /// What the search compares (`query`), which is the prompt and each setting it
    /// knows by a name.
    fn searched(&self) -> String {
        use crate::query::{Setting, fold};
        let mut at = self.prompt.len().min(SEARCHED_MAX);
        while !self.prompt.is_char_boundary(at) {
            at -= 1;
        }
        let mut made = crate::query::Made::new(fold(&self.prompt[..at]));
        for (label, value) in self.lines().0 {
            match label {
                "info.model" => made.add(Setting::Model, &value),
                "info.lora" => value.lines().for_each(|lora| made.add(Setting::Lora, lora)),
                "info.seed" => made.add(Setting::Seed, &value),
                "info.steps" => made.add(Setting::Steps, &value),
                "info.cfg" => made.add(Setting::Cfg, &value),
                "info.sampler" => made.add(Setting::Sampler, &value),
                _ => {}
            }
        }
        for (name, value) in self.settings.as_deref().map_or_default(split_settings) {
            match name {
                // A file may be known by it where the name is known too.
                "Model hash" => made.add(Setting::Model, &value),
                "Size" => made.add(Setting::Size, &value),
                _ => {}
            }
        }
        made.text()
    }

    /// The settings as lines, each with the key of its label, and the others as they
    /// are written. A line that the picture says nothing for is left out.
    pub fn lines(&self) -> (Vec<(&'static str, String)>, Option<String>) {
        let mut left = self.settings.as_deref().map_or_default(split_settings);
        let mut take = |name: &str| {
            let at = left.iter().position(|(n, v)| *n == name && !v.is_empty())?;
            Some(left.remove(at).1)
        };
        let mut lines = Vec::new();
        for (label, names) in LINES {
            let Some(mut value) = names.iter().find_map(|n| take(n)) else { continue };
            // Newer versions write the sampler's schedule apart.
            if label == "info.sampler"
                && let Some(schedule) = take("Schedule type").filter(|s| s != "Automatic")
            {
                value = format!("{value} {schedule}");
            }
            lines.push((label, value));
        }
        let loras = loras(&self.prompt, take("Lora hashes"), take("LoRA"));
        if !loras.is_empty() {
            let after_model = usize::from(lines.first().is_some_and(|(label, _)| *label == "info.model"));
            lines.insert(after_model, ("info.lora", loras.join("\n")));
        }
        let rest: Vec<String> = left.iter().map(|(n, v)| format!("{n}: {v}")).collect();
        (lines, (!rest.is_empty()).then(|| rest.join(", ")))
    }
}

/// The names and values of "Steps: 20, Lora hashes: \"a: 1, b: 2\", Seed: 3". A
/// comma parts two only outside quotes and before another name.
fn split_settings(settings: &str) -> Vec<(&str, String)> {
    let mut parts: Vec<&str> = Vec::new();
    let (mut from, mut quoted, mut escaped) = (0, false, false);
    for (at, c) in settings.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                let next = settings[at + 1..].split([',', '"']).next().unwrap_or_default();
                if next.starts_with(' ') && (next.contains(": ") || next.ends_with(':')) {
                    parts.push(&settings[from..at]);
                    from = at + 1;
                }
            }
            _ => {}
        }
    }
    parts.push(&settings[from..]);
    parts.into_iter().filter_map(|p| p.trim().split_once(':')).map(|(n, v)| (n.trim(), v.trim().to_string())).collect()
}

/// The LoRAs a picture was made with, each with its strength where that is known.
/// AUTOMATIC1111 writes them into the prompt as `<lora:name:0.8>`, and those it
/// found into "Lora hashes". `given` is the list of other generators.
fn loras(prompt: &str, hashes: Option<String>, given: Option<String>) -> Vec<String> {
    let mut out: Vec<String> = given.iter().flat_map(|g| g.split("; ")).map(str::to_string).collect();
    let mut tags = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for tag in prompt.split("<lora:").skip(1).filter_map(|t| t.split_once('>')).map(|(tag, _)| tag) {
        let mut parts = tag.split(':');
        let (name, strength) = (parts.next().unwrap_or_default(), parts.next());
        if !name.is_empty() && tags.insert((name, strength)) {
            names.insert(name);
            out.push(strength.map_or_else(|| name.to_string(), |strength| format!("{name} {strength}")));
        }
    }
    let hashes = hashes.unwrap_or_default();
    for name in hashes.trim_matches('"').split(", ").filter_map(|h| h.split_once(':')).map(|(name, _)| name.trim()) {
        if names.insert(name) {
            out.push(name.to_string());
        }
    }
    out
}

/// The generation of the picture at `path`, if a generator wrote one.
pub fn read(path: &Path) -> Option<Generation> {
    read_up_to(path, PngPart::Whole)
}

/// The prompt and settings of the picture or video at `path` as the search compares
/// them (`query::Made`), empty without any. None when the file cannot be opened now.
///
/// It is read for every picture of a library, so a PNG is read only up to its
/// pixels, where every generator known here writes the prompt, and at its end, where
/// some programs put it when they save the picture again. The rest of the file, nearly
/// all of it, made reading a library many times slower.
pub fn searched(path: &Path) -> Option<String> {
    let Some(g) = read_up_to(path, PngPart::BeforePixels) else {
        return std::fs::File::open(path).is_ok().then(String::new);
    };
    Some(g.searched())
}

/// Whether a file with the name of `path` can hold a prompt read here.
pub fn may_have(path: &Path) -> bool {
    is_png(path) || reads_exif_comment(path) || crate::clip_text::may_have(path)
}

/// How much of a PNG is read for its text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PngPart {
    BeforePixels,
    Whole,
}

fn read_up_to(path: &Path, part: PngPart) -> Option<Generation> {
    if is_png(path) {
        return png_text(path, part)
            .and_then(|text| from_png_text(&text))
            .or_else(|| match part {
                PngPart::BeforePixels => from_png_text(&text_at_end(path)?),
                PngPart::Whole => None,
            })
            .or_else(|| from_png_text(&in_pixels(path)?));
    }
    if reads_exif_comment(path) {
        let exif = crate::exif_block::read_lenient(path)?;
        return user_comment(&exif)
            .and_then(|text| from_comment(&text))
            .or_else(|| comfyui(&graph_in_exif(&exif)?, savers_of(path)));
    }
    if crate::clip_text::may_have(path) {
        return from_clip_text(&crate::clip_text::read(path), savers_of(path));
    }
    None
}

fn is_png(path: &Path) -> bool {
    crate::media::ext_lower(path).is_some_and(|e| e == "png")
}

/// Whether a generator keeps its parameters in the Exif comment of the file at
/// `path`, which is so for a JPEG (by any of its names) and a WebP.
fn reads_exif_comment(path: &Path) -> bool {
    crate::media::ext_lower(path).is_some_and(|e| e == "webp" || crate::media::JPEG.contains(&e.as_str()))
}

/// The parameters in an Exif comment. Cameras and editors write captions there
/// too, so only a generator's JSON or AUTOMATIC1111's settings line counts.
fn from_comment(text: &str) -> Option<Generation> {
    if let Some(json) = text.starts_with('{').then(|| serde_json::from_str(text).ok()).flatten()
        && let serde_json::Value::Object(json) = json
        && json.keys().any(|k| is_easy(k))
    {
        return easydiffusion(&json);
    }
    match json_parameters(text) {
        Some((keys, json)) => keys.read(&json),
        None => a1111(text).filter(|g| g.settings.is_some()),
    }
}

/// The keywords read. Other text, maybe large, is left compressed.
const KEYWORDS: [&str; 6] = ["parameters", "invokeai_metadata", "prompt", "Description", "Comment", "Software"];
/// Those EasyDiffusion writes a setting each under. With its sidecar files as text it
/// uses the second name of each.
const EASY_KEYWORDS: [[&str; 2]; 11] = [
    ["prompt", "Prompt"],
    ["negative_prompt", "Negative Prompt"],
    ["num_inference_steps", "Steps"],
    ["sampler_name", "Sampler"],
    ["guidance_scale", "Guidance Scale"],
    ["seed", "Seed"],
    ["width", "Width"],
    ["height", "Height"],
    ["use_stable_diffusion_model", "Stable Diffusion model"],
    ["use_lora_model", "LoRA model"],
    ["lora_alpha", "LoRA Strength"],
];
/// The most a compressed text chunk is inflated to.
const INFLATE_MAX: usize = 1 << 20;
/// The most bytes of a prompt that are searched. Real ones are far shorter, and
/// a file made to be large does not fill the memory.
const SEARCHED_MAX: usize = 64 << 10;
/// The most of a prompt the panel lays out. The copy button takes it all.
const SHOWN_MAX: usize = 4000;

/// `text` cut to what the panel shows, with "…" where it was cut.
pub fn shown(text: &str) -> String {
    match text.char_indices().nth(SHOWN_MAX) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// A PNG's text chunks (tEXt, zTXt and iTXt), keyword and text.
fn png_text(path: &Path, part: PngPart) -> Option<Vec<(String, String)>> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut reader = png::Decoder::new(file).read_info().ok()?;
    // Text chunks may come after the image data too (NovelAI's Comment,
    // after its Description), which `read_info` stops before: read to the
    // end, so a prompt split around the image data is read whole.
    if part == PngPart::Whole {
        let _ = reader.finish();
    }
    Some(text_chunks(reader.info()))
}

/// The text chunks at the end of the PNG at `path`, looked for in its last bytes alone.
fn text_at_end(path: &Path) -> Option<Vec<(String, String)>> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    /// Far more than a prompt with its settings.
    const TAIL: u64 = 64 << 10;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    // From a text chunk on it is chunk after chunk to the end. The same letters in the
    // pixels lead elsewhere.
    let to_the_end = |mut at: usize| loop {
        let long = u32::from_be_bytes(*tail.get(at..)?.first_chunk()?) as usize;
        match tail.get(at + 4..at + 8)? {
            b"IEND" => return (at + 12 == tail.len()).then_some(at),
            // One before the pixels, of a small file.
            b"IDAT" => return None,
            _ => {}
        }
        at = at.checked_add(long)?.checked_add(12)?;
    };
    let texts_from = |at: &usize| matches!(&tail[at + 4..at + 8], b"tEXt" | b"zTXt" | b"iTXt");
    let from = (0..tail.len().saturating_sub(7)).filter(texts_from).find_map(|at| Some(at..to_the_end(at)?))?;
    // Read as those of a picture of one pixel, before its data.
    let small = [&ONE_PIXEL[..], &tail[from], b"\0\0\0\0IDAT\x35\xaf\x06\x1e"].concat();
    Some(text_chunks(png::Decoder::new(std::io::Cursor::new(small)).read_info().ok()?.info()))
}

/// The start of a gray PNG of one pixel.
const ONE_PIXEL: &[u8; 33] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55";

fn text_chunks(info: &png::Info) -> Vec<(String, String)> {
    let wanted = |k: &str| KEYWORDS.contains(&k) || EASY_KEYWORDS.as_flattened().contains(&k);
    let mut out: Vec<(String, String)> = info
        .uncompressed_latin1_text
        .iter()
        .filter(|t| wanted(&t.keyword))
        .map(|t| (t.keyword.clone(), t.text.clone()))
        .collect();
    for t in info.compressed_latin1_text.iter().filter(|t| wanted(&t.keyword)) {
        let mut t = t.clone();
        if t.decompress_text_with_limit(INFLATE_MAX).is_ok()
            && let Ok(text) = t.get_text()
        {
            out.push((t.keyword.clone(), text));
        }
    }
    for t in info.utf8_text.iter().filter(|t| wanted(&t.keyword)) {
        let mut t = t.clone();
        if t.decompress_text_with_limit(INFLATE_MAX).is_ok()
            && let Ok(text) = t.get_text()
        {
            out.push((t.keyword.clone(), text));
        }
    }
    out
}

/// What NovelAI starts the copy in the pixels with.
const IN_PIXELS: &[u8; 15] = b"stealth_pngcomp";

/// The texts NovelAI also writes into the lowest bits of a PNG's transparency,
/// down each column from the left. They stay when a program or a site takes the
/// text chunks out.
///
/// The mark at their start lies in the first 120 rows, so a picture without it
/// costs those rows and not a whole decode.
fn in_pixels(path: &Path) -> Option<Vec<(String, String)>> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut reader = png::Decoder::new(file).read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width as usize, info.height as usize);
    if info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.interlaced
        || h < IN_PIXELS.len() * 8
        || w.checked_mul(h)? > 200_000_000
    {
        return None;
    }
    let byte = |bits: &[u8]| bits.iter().fold(0u8, |b, bit| b << 1 | (bit & 1));
    let mut mark = Vec::with_capacity(IN_PIXELS.len() * 8);
    // The bits, row by row, eight to a byte.
    let stride = w.div_ceil(8);
    let mut bits: Vec<u8> = Vec::new();
    while let Some(row) = reader.next_row().ok()? {
        let row = row.data();
        if mark.len() < IN_PIXELS.len() * 8 {
            mark.push(row[3]);
            if mark.len().is_multiple_of(8) {
                let k = mark.len() / 8 - 1;
                if byte(&mark[k * 8..]) != IN_PIXELS[k] {
                    return None;
                }
            }
        }
        let at = bits.len();
        bits.resize(at + stride, 0);
        for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
            bits[at + x / 8] |= (p[3] & 1) << (7 - x % 8);
        }
    }
    let bit = |k: usize| bits.get(k % h * stride + k / h / 8).map_or(0, |b| b >> (7 - k / h % 8) & 1);
    let read = |at: usize| (0..8).fold(0u8, |b, k| b << 1 | bit(at * 8 + k));
    let start = IN_PIXELS.len();
    let len = u32::from_be_bytes(std::array::from_fn(|k| read(start + k))) as usize / 8;
    if len > INFLATE_MAX || start + 4 + len > w * h / 8 {
        return None;
    }
    let packed: Vec<u8> = (0..len).map(|k| read(start + 4 + k)).collect();
    let mut text = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(flate2::read::GzDecoder::new(&packed[..]), INFLATE_MAX as u64),
        &mut text,
    )
    .ok()?;
    let json: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&text).ok()?;
    let mut out: Vec<(String, String)> = json.iter().map(|(k, v)| (k.clone(), plain(v))).collect();
    // Only NovelAI writes them.
    out.retain(|(k, _)| k != "Software");
    out.push(("Software".into(), "NovelAI".into()));
    Some(out)
}

fn from_png_text(text: &[(String, String)]) -> Option<Generation> {
    let get = |k: &str| text.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    if let Some(p) = get("parameters") {
        return match json_parameters(p) {
            Some((keys, json)) => keys.read(&json),
            None => a1111(p),
        };
    }
    // Beside it InvokeAI may write its graph, under a keyword of its own.
    if let Some(m) = get("invokeai_metadata") {
        return INVOKEAI.read(&serde_json::from_str(m).ok()?);
    }
    if get("Software") == Some("NovelAI") {
        return novelai(get("Description")?, get("Comment"));
    }
    if text.iter().any(|(k, _)| is_easy(k)) {
        let one = |(k, v): &(String, String)| (k.clone(), serde_json::Value::String(v.clone()));
        return easydiffusion(&text.iter().map(one).collect());
    }
    comfyui(get("prompt")?, &IN_PNG)
}

/// Whether only EasyDiffusion calls a setting `keyword`.
fn is_easy(keyword: &str) -> bool {
    matches!(keyword, "use_stable_diffusion_model" | "Stable Diffusion model")
}

/// What EasyDiffusion says of a picture. In a PNG each value is as Python prints it, so
/// that None stands for nothing and a list has brackets.
fn easydiffusion(json: &serde_json::Map<String, serde_json::Value>) -> Option<Generation> {
    let given = |v: &serde_json::Value| Some(plain(v)).filter(|v| !v.is_empty() && v != "None" && v != "null");
    let get = |name: &str| {
        let names = EASY_KEYWORDS.iter().find(|names| names[0] == name)?;
        names.iter().find_map(|k| json.get(*k)).and_then(given)
    };
    let mut settings = Vec::new();
    for (label, name) in [
        ("Steps", "num_inference_steps"),
        ("Sampler", "sampler_name"),
        ("CFG scale", "guidance_scale"),
        ("Seed", "seed"),
    ] {
        settings.extend(get(name).map(|v| format!("{label}: {v}")));
    }
    settings.extend(get("width").zip(get("height")).map(|(w, h)| format!("Size: {w}x{h}")));
    settings.extend(get("use_stable_diffusion_model").map(|m| format!("Model: {m}")));
    // One, or a list of them and one of their strengths.
    let list = |name: &str| {
        let names = EASY_KEYWORDS.iter().find(|names| names[0] == name);
        match names.and_then(|names| names.iter().find_map(|k| json.get(*k))) {
            Some(serde_json::Value::Array(all)) => all.iter().filter_map(given).collect(),
            _ => python_list(&get(name).unwrap_or_default()),
        }
    };
    let strengths = list("lora_alpha");
    let one = |(k, name): (usize, String)| strengths.get(k).map_or_else(|| name.clone(), |s| format!("{name} {s}"));
    let loras: Vec<String> = list("use_lora_model").into_iter().enumerate().map(one).collect();
    settings.extend((!loras.is_empty()).then(|| format!("LoRA: {}", loras.join("; "))));
    let prompt = get("prompt").unwrap_or_default();
    (!prompt.is_empty() || !settings.is_empty()).then(|| Generation {
        tool: "EasyDiffusion",
        prompt,
        negative: get("negative_prompt"),
        settings: (!settings.is_empty()).then(|| settings.join(", ")),
    })
}

/// The values of a list as Python prints it (`['a', "b's"]`), or parted by commas alone.
fn python_list(text: &str) -> Vec<String> {
    let text = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(text);
    let (mut all, mut one) = (Vec::new(), String::new());
    let (mut quoted, mut escaped) = (None, false);
    for c in text.chars() {
        match (c, quoted) {
            _ if std::mem::take(&mut escaped) => one.push(c),
            ('\\', Some(_)) => escaped = true,
            (c, Some(q)) if c == q => quoted = None,
            ('"' | '\'', None) if one.trim().is_empty() => quoted = Some(c),
            (',', None) => all.push(std::mem::take(&mut one)),
            _ => one.push(c),
        }
    }
    all.push(one);
    all.into_iter().map(|one| one.trim().to_string()).filter(|one| !one.is_empty()).collect()
}

/// The graph ComfyUI saved with a video. A comment with JSON is of the VideoHelperSuite
/// nodes up to 2025, where the graph may be a text within the JSON.
fn from_clip_text(text: &[(String, String)], savers: &[&str]) -> Option<Generation> {
    let get = |k: &str| text.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str());
    if let Some(graph) = get("prompt") {
        return comfyui(graph, savers);
    }
    let comment: serde_json::Value = serde_json::from_str(get("comment").filter(|c| c.starts_with('{'))?).ok()?;
    comfyui(&plain(comment.get("prompt")?), savers)
}

/// The graph ComfyUI writes into a WebP as `prompt:{...}`, where a camera has its model.
fn graph_in_exif(exif: &exif::Exif) -> Option<String> {
    let exif::Value::Ascii(parts) = &exif.get_field(exif::Tag::Model, exif::In::PRIMARY)?.value else { return None };
    let text = parts.first()?.strip_prefix(b"prompt:")?;
    Some(String::from_utf8_lossy(text).trim_end_matches('\0').to_string())
}

/// The Exif user comment of a JPEG or WebP, as text. AUTOMATIC1111 writes its
/// parameters there in UTF-16 after "UNICODE\0".
fn user_comment(exif: &exif::Exif) -> Option<String> {
    if let Some(field) = exif.get_field(exif::Tag::UserComment, exif::In::PRIMARY)
        && let exif::Value::Undefined(bytes, _) = &field.value
    {
        return decode_comment(bytes);
    }
    // Fooocus puts it in the first directory and not in the Exif one, as plain
    // text.
    let field = exif.get_field(exif::Tag(exif::Context::Tiff, 0x9286), exif::In::PRIMARY)?;
    let exif::Value::Ascii(parts) = &field.value else { return None };
    Some(String::from_utf8_lossy(parts.first()?).into_owned())
}

fn decode_comment(bytes: &[u8]) -> Option<String> {
    let (code, body) = bytes.split_at_checked(8)?;
    let text = match code {
        b"UNICODE\0" => {
            // Big-endian as A1111 writes it, little-endian from some tools.
            // Text that is mostly ASCII (the settings line always is) has
            // its zero bytes first in each pair when big-endian.
            let zeros = |odd: usize| body.iter().skip(odd).step_by(2).filter(|&&b| b == 0).count();
            let be = zeros(0) >= zeros(1);
            let units =
                body.as_chunks::<2>().0.iter().map(|&c| if be { u16::from_be_bytes(c) } else { u16::from_le_bytes(c) });
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        b"ASCII\0\0\0" | b"\0\0\0\0\0\0\0\0" => String::from_utf8_lossy(body).into_owned(),
        _ => return None,
    };
    let text = text.trim_end_matches('\0').trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Where a generator that writes JSON keeps what is shown, as JSON pointers.
/// Any of it can be missing.
struct JsonKeys {
    tool: &'static str,
    prompt: &'static str,
    negative: &'static str,
    /// Each with the label AUTOMATIC1111 gives it.
    settings: &'static [(&'static str, &'static str)],
    /// The width and height, in one text or two.
    size: &'static [&'static str],
}

static SWARMUI: JsonKeys = JsonKeys {
    tool: "SwarmUI",
    prompt: "/sui_image_params/prompt",
    negative: "/sui_image_params/negativeprompt",
    settings: &[
        ("Steps", "/sui_image_params/steps"),
        ("Sampler", "/sui_image_params/sampler"),
        ("CFG scale", "/sui_image_params/cfgscale"),
        ("Seed", "/sui_image_params/seed"),
        ("Model", "/sui_image_params/model"),
    ],
    size: &["/sui_image_params/width", "/sui_image_params/height"],
};
/// The prompts are those typed. `full_prompt` has the words of the styles too.
static FOOOCUS: JsonKeys = JsonKeys {
    tool: "Fooocus",
    prompt: "/prompt",
    negative: "/negative_prompt",
    settings: &[
        ("Steps", "/steps"),
        ("Sampler", "/sampler"),
        ("CFG scale", "/guidance_scale"),
        ("Seed", "/seed"),
        ("Model", "/base_model"),
    ],
    size: &["/resolution"],
};
static INVOKEAI: JsonKeys = JsonKeys {
    tool: "InvokeAI",
    prompt: "/positive_prompt",
    negative: "/negative_prompt",
    settings: &[
        ("Steps", "/steps"),
        ("Sampler", "/scheduler"),
        ("CFG scale", "/cfg_scale"),
        ("Seed", "/seed"),
        ("Model", "/model/name"),
        // Up to version 3.
        ("Model", "/model/model_name"),
    ],
    size: &["/width", "/height"],
};

impl JsonKeys {
    fn read(&self, json: &serde_json::Value) -> Option<Generation> {
        let at = |key: &str| json.pointer(key).filter(|v| !v.is_null()).map(plain).filter(|v| !v.is_empty());
        let mut settings: Vec<String> =
            self.settings.iter().filter_map(|(label, key)| Some(format!("{label}: {}", at(key)?))).collect();
        let size: Vec<String> = self.size.iter().filter_map(|key| at(key)).collect();
        let size = size.join(" ");
        let sides: Vec<&str> = size.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
        if let [w, h] = sides[..] {
            settings.push(format!("Size: {w}x{h}"));
        }
        let prompt = at(self.prompt).unwrap_or_default();
        (!prompt.is_empty() || !settings.is_empty()).then(|| Generation {
            tool: self.tool,
            prompt,
            negative: at(self.negative),
            settings: (!settings.is_empty()).then(|| settings.join(", ")),
        })
    }
}

/// The JSON of a generator that writes it where AUTOMATIC1111 writes its lines,
/// and where that generator keeps what is shown. None for any other text.
fn json_parameters(text: &str) -> Option<(&'static JsonKeys, serde_json::Value)> {
    if !text.starts_with('{') {
        return None;
    }
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let keys = if json.get("sui_image_params").is_some() {
        &SWARMUI
    } else if json.get("full_prompt").is_some() && json.get("base_model").is_some() {
        // It names itself only outside this text.
        &FOOOCUS
    } else {
        return None;
    };
    Some((keys, json))
}

/// Reads "prompt\nNegative prompt: …\nSteps: 20, Sampler: …". The prompt and
/// the negative may run over several lines. The settings are the last line that
/// starts with "Steps:".
fn a1111(text: &str) -> Option<Generation> {
    let lines: Vec<&str> = text.lines().collect();
    let settings_at = lines.iter().rposition(|l| l.starts_with("Steps:"));
    let body = &lines[..settings_at.unwrap_or(lines.len())];
    let neg_at = body.iter().position(|l| l.starts_with("Negative prompt:"));
    let prompt = body[..neg_at.unwrap_or(body.len())].join("\n").trim().to_string();
    let negative = neg_at.map(|k| {
        let mut n = body[k..].join("\n");
        n.replace_range(.."Negative prompt:".len(), "");
        n.trim().to_string()
    });
    if prompt.is_empty() && settings_at.is_none() {
        return None;
    }
    Some(Generation {
        tool: "AUTOMATIC1111",
        prompt,
        negative: negative.filter(|n| !n.is_empty()),
        settings: settings_at.map(|k| lines[k].trim().to_string()),
    })
}

fn novelai(description: &str, comment: Option<&str>) -> Option<Generation> {
    let c: Option<serde_json::Value> = comment.and_then(|c| serde_json::from_str(c).ok());
    let field = |k: &str| c.as_ref().and_then(|c| c.get(k)).filter(|v| !v.is_null());
    let mut settings = Vec::new();
    for (label, key) in [("Steps", "steps"), ("Sampler", "sampler"), ("Seed", "seed"), ("Scale", "scale")] {
        if let Some(v) = field(key) {
            settings.push(format!("{label}: {}", plain(v)));
        }
    }
    settings.extend(field("width").zip(field("height")).map(|(w, h)| format!("Size: {}x{}", plain(w), plain(h))));
    Some(Generation {
        tool: "NovelAI",
        prompt: description.trim().to_string(),
        negative: field("uc").map(plain).filter(|n| !n.is_empty()),
        settings: (!settings.is_empty()).then(|| settings.join(", ")),
    })
}

/// A JSON value as text, a string without its quotes.
fn plain(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.trim().to_string(),
        v => v.to_string(),
    }
}

/// The nodes that save a file, those of its format first. One graph can save a video, a
/// moving picture and stills, each of another sampler.
const IN_PNG: [&str; 6] = ["SaveImage", "VideoCombine", "SaveAnimated", "SaveVideo", "SaveWEBM", "Save"];
const IN_WEBP: [&str; 6] = ["SaveAnimatedWEBP", "VideoCombine", "SaveImage", "SaveVideo", "SaveWEBM", "Save"];
const IN_WEBM: [&str; 6] = ["SaveWEBM", "VideoCombine", "SaveVideo", "SaveAnimated", "SaveImage", "Save"];
const IN_MP4: [&str; 6] = ["SaveVideo", "VideoCombine", "SaveWEBM", "SaveAnimated", "SaveImage", "Save"];

fn savers_of(path: &Path) -> &'static [&'static str] {
    match crate::media::ext_lower(path).as_deref() {
        Some("webp") => &IN_WEBP,
        Some("webm" | "mkv") => &IN_WEBM,
        _ => &IN_MP4,
    }
}

/// What ComfyUI's graph says of the sampler whose result was saved: its
/// settings, and the text its positive and negative inputs were encoded from. `savers`
/// are the nodes that may have saved it.
fn comfyui(graph: &str, savers: &[&str]) -> Option<Generation> {
    let g: serde_json::Value = serde_json::from_str(graph).ok()?;
    let nodes = g.as_object()?;
    let is_sampler = |n: &serde_json::Value| {
        let i = &n["inputs"];
        i.get("positive").is_some() && i.get("negative").is_some() && i.get("model").is_some()
            || n["class_type"].as_str().is_some_and(|c| c.contains("Sampler")) && i.get("positive").is_some()
    };
    let sampler = saved_sampler(nodes, savers, &is_sampler)
        .or_else(|| {
            let mut ids: Vec<&String> = nodes.keys().filter(|k| is_sampler(&nodes[*k])).collect();
            ids.sort_by_key(|k| k.parse::<u64>().unwrap_or(u64::MAX));
            ids.first().map(|k| &nodes[*k])
        })
        .or_else(|| {
            nodes.values().find(|n| n["inputs"].get("positive").is_some() && n["inputs"].get("negative").is_some())
        })?;
    let inputs = &sampler["inputs"];
    let prompt = texts(nodes, &inputs["positive"]).join("\n");
    let negative = texts(nodes, &inputs["negative"]).join("\n");
    let mut settings = Vec::new();
    for (label, key) in
        [("Steps", "steps"), ("Sampler", "sampler_name"), ("Seed", "seed"), ("Seed", "noise_seed"), ("CFG", "cfg")]
    {
        if let Some(v) = inputs.get(key).filter(|v| !v.is_array() && !v.is_null()) {
            settings.push(format!("{label}: {}", plain(v)));
        }
    }
    settings.extend(latent_size(nodes, sampler).map(|(w, h)| format!("Size: {w}x{h}")));
    // The checkpoint this sampler's model comes from (through LoRA loaders
    // and the like): a workflow with a base and a refiner has two.
    let ckpt = |n: &serde_json::Value| {
        ["ckpt_name", "unet_name"].iter().find_map(|k| n["inputs"].get(*k).filter(|v| v.is_string()).map(plain))
    };
    let (model, loras) = model_of(nodes, sampler, &ckpt);
    let model = model.or_else(|| nodes.values().find_map(ckpt));
    settings.extend(model.map(|m| format!("Model: {m}")));
    settings.extend((!loras.is_empty()).then(|| format!("LoRA: {}", loras.join("; "))));
    if prompt.is_empty() && settings.is_empty() {
        return None;
    }
    Some(Generation {
        tool: "ComfyUI",
        prompt,
        negative: (!negative.is_empty()).then_some(negative),
        settings: (!settings.is_empty()).then(|| settings.join(", ")),
    })
}

/// The size of the empty picture `sampler` began with, or of the one it was enlarged to
/// before.
fn latent_size(nodes: &serde_json::Map<String, serde_json::Value>, sampler: &serde_json::Value) -> Option<(u64, u64)> {
    let (mut node, mut larger) = (sampler, 1.0);
    for _ in 0..nodes.len() {
        let inputs = &node["inputs"];
        if let (Some(w), Some(h)) = (inputs["width"].as_u64(), inputs["height"].as_u64()) {
            // A latent has a point for every 8 pixels.
            let side = |n: u64| (n as f64 / 8.0 * larger).round() as u64 * 8;
            return Some(if larger == 1.0 { (w, h) } else { (side(w), side(h)) });
        }
        // One from another node is not known.
        if let Some(by) = inputs.get("scale_by") {
            larger *= by.as_f64()?;
        }
        let from = ["latent_image", "samples", "latent"].iter().find_map(|k| link_id(&inputs[*k]))?;
        node = nodes.get(&from)?;
    }
    None
}

/// The first checkpoint found going back from `sampler` along "model" inputs, and
/// the LoRAs on the way, in the order they are put on.
fn model_of(
    nodes: &serde_json::Map<String, serde_json::Value>,
    sampler: &serde_json::Value,
    ckpt: &dyn Fn(&serde_json::Value) -> Option<String>,
) -> (Option<String>, Vec<String>) {
    let (mut model, mut loras) = (None, Vec::new());
    let mut at = link_id(&sampler["inputs"]["model"]);
    // A chain of loaders, never round in circles.
    for _ in 0..nodes.len() {
        let Some(node) = at.and_then(|id| nodes.get(&id)) else { break };
        model = ckpt(node);
        if model.is_some() {
            break;
        }
        let inputs = &node["inputs"];
        if let Some(name) = inputs["lora_name"].as_str() {
            let strength = inputs["strength_model"].as_f64().map_or_default(|s| format!(" {s}"));
            loras.insert(0, format!("{name}{strength}"));
        }
        at = link_id(&inputs["model"]);
    }
    (model, loras)
}

/// The sampler the saved image came from, looked for back from the first of `savers` the
/// graph has, through its inputs, nearest first.
fn saved_sampler<'a>(
    nodes: &'a serde_json::Map<String, serde_json::Value>,
    savers: &[&str],
    is_sampler: &dyn Fn(&serde_json::Value) -> bool,
) -> Option<&'a serde_json::Value> {
    let of = |name: &&str| nodes.values().find(|n| n["class_type"].as_str().is_some_and(|c| c.contains(*name)));
    let save = savers.iter().find_map(of)?;
    let mut queue: std::collections::VecDeque<&serde_json::Value> = [save].into();
    let mut seen = std::collections::HashSet::new();
    while let Some(n) = queue.pop_front() {
        let Some(inputs) = n["inputs"].as_object() else { continue };
        for v in inputs.values() {
            let Some(id) = link_id(v) else { continue };
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(next) = nodes.get(&id) else { continue };
            if is_sampler(next) {
                return Some(next);
            }
            queue.push_back(next);
        }
    }
    None
}

/// The node a link (["node id", slot]) comes from.
fn link_id(link: &serde_json::Value) -> Option<String> {
    let id = link.as_array()?.first()?;
    id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|n| n.to_string()))
}

// How many nodes this thread looked at for their texts, for the tests.
#[cfg(test)]
std::thread_local! { static WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The texts a link leads back to, each node visited once.
fn texts(nodes: &serde_json::Map<String, serde_json::Value>, link: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    text_of(nodes, link, &mut seen, 0, &mut out);
    out
}

/// Collects in `out` the texts a link leads to.
///
/// A link leads to a text input itself, to an encoder's texts, or through nodes
/// that combine or edit conditioning. A node with positive and negative inputs
/// (ControlNet) hands on the one its output slot is.
fn text_of(
    nodes: &serde_json::Map<String, serde_json::Value>,
    link: &serde_json::Value,
    seen: &mut std::collections::HashSet<(String, u64)>,
    depth: usize,
    out: &mut Vec<String>,
) {
    if let Some(s) = link.as_str() {
        let s = s.trim();
        if !s.is_empty() && !out.iter().any(|t| t == s) {
            out.push(s.to_string());
        }
        return;
    }
    let Some(id) = link_id(link) else { return };
    let slot = link.get(1).and_then(|v| v.as_u64()).unwrap_or(0);
    #[cfg(test)]
    WALKED.set(WALKED.get() + 1);
    // No real graph is this deep, and each step takes stack.
    if depth > 1000 || !seen.insert((id.clone(), slot)) {
        return;
    }
    let Some(inputs) = nodes.get(&id).and_then(|n| n["inputs"].as_object()) else { return };
    // An encoder's own texts ("text", or SDXL's "text_g" and "text_l").
    let own: Vec<&serde_json::Value> =
        ["text", "text_g", "text_l", "prompt"].iter().filter_map(|k| inputs.get(*k)).collect();
    if !own.is_empty() {
        for v in own {
            text_of(nodes, v, seen, depth + 1, out);
        }
        return;
    }
    if let (Some(pos), Some(neg)) = (inputs.get("positive"), inputs.get("negative")) {
        text_of(nodes, if slot == 1 { neg } else { pos }, seen, depth + 1, out);
        return;
    }
    // Otherwise every linked input, in name order.
    let mut keys: Vec<&String> = inputs.keys().filter(|k| inputs[*k].is_array()).collect();
    keys.sort();
    for k in keys {
        text_of(nodes, &inputs[k], seen, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The prompt of what the search compares, without the settings.
    fn prompt_searched(path: &Path) -> Option<String> {
        searched(path).map(|text| text.split(['\n', '\u{1F}']).next().unwrap().to_string())
    }

    /// Files as the programs save them. ComfyUI's are from its own nodes (SaveAnimatedWEBP,
    /// SaveWEBM and SaveVideo), given a graph and a few gray pictures. EasyDiffusion's are from
    /// the calls its sdkit makes to embed the settings, in both ways it names them.
    #[test]
    fn files_saved_by_comfyui_and_easydiffusion_are_read() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated");
        let comfyui = [
            ("info.model", "owl_motion_v2.safetensors"),
            ("info.lora", "feathers.safetensors 0.7"),
            ("info.seed", "774411"),
            ("info.steps", "24"),
            ("info.cfg", "6.5"),
            ("info.sampler", "dpmpp_2m"),
        ];
        let easy = [
            ("info.model", "owl_v2"),
            ("info.lora", "feathers 0.7\nsnow 0.5"),
            ("info.seed", "774411"),
            ("info.steps", "24"),
            ("info.cfg", "6.5"),
            ("info.sampler", "euler_a"),
        ];
        for (file, tool, lines, size) in [
            ("comfyui.webp", "ComfyUI", comfyui, "128x96"),
            ("comfyui.webm", "ComfyUI", comfyui, "128x96"),
            ("comfyui.mp4", "ComfyUI", comfyui, "128x96"),
            ("easy.png", "EasyDiffusion", easy, "64x64"),
            ("easy.jpg", "EasyDiffusion", easy, "64x64"),
            ("easy.webp", "EasyDiffusion", easy, "64x64"),
            ("easy-text.png", "EasyDiffusion", easy, "64x64"),
        ] {
            let path = folder.join(file);
            let g = read(&path).unwrap_or_else(|| panic!("{file}: nothing read"));
            let says = (g.tool, g.prompt.as_str(), g.negative.as_deref());
            assert_eq!(says, (tool, "an owl on a snowy branch, 梟", Some("blurry")), "{file}");
            let (known, rest) = g.lines();
            let mut lines = lines.map(|(label, value)| (label, value.to_string())).to_vec();
            if file == "easy-text.png" {
                lines[1].1 = "feathers 0.7".into();
            }
            assert_eq!((known, rest), (lines, Some(format!("Size: {size}"))), "{file}");
            assert!(may_have(&path));
            let made = searched(&path).unwrap();
            let query = format!("owl model:owl lora:feathers seed:774411 steps:20-30 cfg:6.5 size:{size}");
            assert!(crate::query::Query::new(&query, true).matches_either("", &made), "{file}: {made:?}");
            assert_eq!(crate::camera::info(&path).camera, None, "{file}: no camera");
        }
    }

    /// The VideoHelperSuite nodes wrote a comment up to 2025, with the graph as it is or as
    /// a text. A comment of a person or a camera is none.
    #[test]
    fn the_graph_in_the_comment_of_a_video_is_read() {
        let graph = serde_json::json!({
            "1": {"class_type": "KSampler", "inputs": {"seed": 5, "positive": "a whale", "negative": ""}},
            "2": {"class_type": "VHS_VideoCombine", "inputs": {"images": ["1", 0]}},
        });
        for prompt in [graph.clone(), graph.to_string().into()] {
            let comment = serde_json::json!({"prompt": prompt, "workflow": {}}).to_string();
            let g = from_clip_text(&[("comment".to_string(), comment)], &IN_MP4).unwrap();
            assert_eq!((g.prompt.as_str(), g.settings.as_deref()), ("a whale", Some("Seed: 5")));
        }
        for other in ["a holiday", "{}", "{\"prompt\": 3}", "{broken"] {
            assert_eq!(from_clip_text(&[("comment".to_string(), other.to_string())], &IN_MP4), None, "{other}");
        }
    }

    /// Each file one graph saves is of the sampler that made it.
    #[test]
    fn a_video_and_pictures_of_one_graph_each_have_their_sampler() {
        let graph = r#"{
            "1": {"class_type": "KSampler", "inputs": {"seed": 1, "positive": "a still", "negative": ""}},
            "2": {"class_type": "KSampler", "inputs": {"seed": 2, "positive": "a video", "negative": ""}},
            "3": {"class_type": "KSampler", "inputs": {"seed": 3, "positive": "a loop", "negative": ""}},
            "4": {"class_type": "KSampler", "inputs": {"seed": 4, "positive": "a clip", "negative": ""}},
            "5": {"class_type": "SaveImage", "inputs": {"images": ["1", 0]}},
            "6": {"class_type": "SaveVideo", "inputs": {"video": ["2", 0]}},
            "7": {"class_type": "SaveAnimatedWEBP", "inputs": {"images": ["3", 0]}},
            "8": {"class_type": "SaveWEBM", "inputs": {"images": ["4", 0]}}
        }"#;
        assert_eq!(comfyui(graph, &IN_PNG).unwrap().prompt, "a still");
        for (file, prompt) in [("a.mp4", "a video"), ("a.webp", "a loop"), ("a.webm", "a clip")] {
            assert_eq!(comfyui(graph, savers_of(Path::new(file))).unwrap().prompt, prompt, "{file}");
        }
    }

    /// An upscale between the empty picture and the sampler counts, and one of an unknown
    /// factor leaves the size out.
    #[test]
    fn the_size_of_a_comfyui_picture_is_the_one_it_was_enlarged_to() {
        let of = |by: &str| {
            let graph = format!(
                r#"{{"1": {{"class_type": "EmptyLatentImage", "inputs": {{"width": 512, "height": 768}}}},
                    "2": {{"class_type": "LatentUpscaleBy", "inputs": {{"scale_by": {by}, "samples": ["1", 0]}}}},
                    "3": {{"class_type": "KSampler", "inputs": {{"seed": 1, "positive": "x", "negative": "", "latent_image": ["2", 0]}}}}}}"#
            );
            comfyui(&graph, &IN_PNG).unwrap().settings.unwrap()
        };
        assert_eq!(of("2"), "Seed: 1, Size: 1024x1536");
        assert_eq!(of("1.5"), "Seed: 1, Size: 768x1152");
        assert_eq!(of(r#"["9", 0]"#), "Seed: 1");
    }

    #[test]
    fn a_list_of_loras_keeps_the_commas_in_a_name() {
        assert_eq!(python_list(r#"['ink, wash', "owl's"]"#), ["ink, wash", "owl's"]);
        assert_eq!(python_list(r"['it\'s', 'b']"), ["it's", "b"]);
        assert_eq!(python_list("feathers, snow"), ["feathers", "snow"]);
        assert_eq!(python_list("[0.7, 0.5]"), ["0.7", "0.5"]);
        assert_eq!((python_list("[]").len(), python_list("['open").len()), (0, 1));
        let json = serde_json::json!({"use_stable_diffusion_model": "m", "use_lora_model": ["ink, wash", "snow"], "lora_alpha": [0.7, 0.5]});
        let g = easydiffusion(json.as_object().unwrap()).unwrap();
        assert_eq!(g.lines().0[1].1, "ink, wash 0.7\nsnow 0.5");
    }

    /// A LoRA whose name ends in a number is found by all of it, its strength known or not.
    #[test]
    fn a_lora_with_a_number_in_its_name_is_found() {
        for text in ["x\nSteps: 20, Lora hashes: \"Style 2: abc123\"", "x <lora:Style 2:0.7>\nSteps: 20"] {
            let made = a1111(text).unwrap().searched();
            for word in ["lora:style2", "lora:style"] {
                assert!(crate::query::Query::new(word, true).matches_either("", &made), "{word} in {text}");
            }
        }
    }

    /// Bits written as NovelAI does, down each column.
    fn hide(rgba: &mut [u8], (w, h): (usize, usize), data: &[u8]) {
        for (k, bit) in data.iter().flat_map(|b| (0..8).map(move |i| b >> (7 - i) & 1)).enumerate() {
            let a = &mut rgba[((k % h) * w + k / h) * 4 + 3];
            *a = *a & 254 | bit;
        }
    }

    fn noisy(w: usize, h: usize, a: u8) -> Vec<u8> {
        let mut x = 7u32;
        let mut step = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 29) as u8
        };
        (0..w * h)
            .flat_map(|k| {
                [((k % w / 8) as u8).wrapping_add(step()), ((k / w / 8) as u8).wrapping_add(step()), 90 + step(), a]
            })
            .collect()
    }

    fn write_rgba(path: &Path, rgba: &[u8], (w, h): (usize, usize)) {
        let mut e = png::Encoder::new(std::fs::File::create(path).unwrap(), w as u32, h as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_compression(png::Compression::Fast);
        e.write_header().unwrap().write_image_data(rgba).unwrap();
    }

    #[test]
    fn novelai_prompts_are_read_from_the_pixels() {
        let dir = crate::test_dir::TempDir::new("in-pixels");
        let json =
            serde_json::json!({"Description": "an owl, night", "Comment": "{\"steps\": 28, \"uc\": \"blurry\"}"});
        let mut packed = Vec::new();
        let mut gz = flate2::write::GzEncoder::new(&mut packed, flate2::Compression::default());
        std::io::Write::write_all(&mut gz, json.to_string().as_bytes()).unwrap();
        gz.finish().unwrap();
        let mut data = IN_PIXELS.to_vec();
        data.extend((packed.len() as u32 * 8).to_be_bytes());
        data.extend(&packed);
        let size = (130, 150);
        let mut rgba = noisy(size.0, size.1, 255);
        let path = dir.join("a.png");
        write_rgba(&path, &rgba, size);
        assert!(in_pixels(&path).is_none());
        hide(&mut rgba, size, &data);
        write_rgba(&path, &rgba, size);
        let g = from_png_text(&in_pixels(&path).unwrap()).unwrap();
        assert_eq!((g.tool, g.prompt.as_str(), g.negative.as_deref()), ("NovelAI", "an owl, night", Some("blurry")));
        assert_eq!(g.settings.as_deref(), Some("Steps: 28"));
        // A length past the picture, or cut data, is no prompt.
        data[15..19].copy_from_slice(&u32::MAX.to_be_bytes());
        hide(&mut rgba, size, &data);
        write_rgba(&path, &rgba, size);
        assert!(in_pixels(&path).is_none());
    }

    /// What looking for the mark costs, against reading the text alone.
    #[test]
    #[ignore = "measures"]
    fn measure_in_pixels() {
        let dir = crate::test_dir::TempDir::new("in-pixels-speed");
        for (size, a) in [((1024, 1536), 255), ((3840, 2160), 255)] {
            let mut rgba = noisy(size.0, size.1, a);
            let plain = dir.join("plain.png");
            write_rgba(&plain, &rgba, size);
            hide(&mut rgba, size, IN_PIXELS);
            let marked = dir.join("marked.png");
            write_rgba(&marked, &rgba, size);
            let per = |f: &dyn Fn()| {
                let t = std::time::Instant::now();
                (0..40).for_each(|_| f());
                t.elapsed().as_secs_f64() * 1000.0 / 40.0
            };
            eprintln!(
                "{size:?}: text {:.3} ms, mark looked for {:.3} ms, all read {:.3} ms",
                per(&|| drop(png_text(&plain, PngPart::BeforePixels))),
                per(&|| drop(in_pixels(&plain))),
                per(&|| drop(in_pixels(&marked)))
            );
        }
    }

    #[test]
    fn automatic1111_parameters_split_into_prompt_negative_and_settings() {
        let g = a1111(
            "photo of a duck\nNegative prompt: monochrome\nSteps: 15, Sampler: UniPC, CFG scale: 5, Seed: 235284042, \
             Size: 512x400, Model: realistic",
        )
        .unwrap();
        assert_eq!(g.tool, "AUTOMATIC1111");
        assert_eq!(g.prompt, "photo of a duck");
        assert_eq!(g.negative.as_deref(), Some("monochrome"));
        assert!(g.settings.unwrap().starts_with("Steps: 15, Sampler: UniPC"));
        // Over several lines, and with no negative.
        let g = a1111("a cat,\non a roof\nSteps: 20, Seed: 1").unwrap();
        assert_eq!((g.prompt.as_str(), g.negative), ("a cat,\non a roof", None));
        let g = a1111("a cat\nNegative prompt: blur,\nnoise\nSteps: 20").unwrap();
        assert_eq!(g.negative.as_deref(), Some("blur,\nnoise"));
        assert_eq!(a1111(""), None);
    }

    /// It writes line breaks between the fields.
    const SWARMUI_TEXT: &str = "{\n  \"sui_image_params\": {\n    \"prompt\": \"a red fox, 夜\",\n    \"model\": \
        \"OfficialStableDiffusion/sd_xl_base_1.0\",\n    \"seed\": 1,\n    \"steps\": 20,\n    \"cfgscale\": 7.0,\n    \
        \"aspectratio\": \"1:1\",\n    \"width\": 1024,\n    \"height\": 768,\n    \"negativeprompt\": \"\",\n    \"swarm_version\": \"0.9.3.1\"\n  },\n  \
        \"sui_extra_data\": {\n    \"date\": \"2025-01-25\"\n  }\n}";
    /// As Python's json.dumps writes it, with only ASCII.
    const FOOOCUS_TEXT: &str = r#"{"base_model": "juggernautXL", "base_model_hash": "aeb7e9e689", "full_negative_prompt": ["bear", "anime"], "full_prompt": ["a red fox, \u591c", "cinematic still"], "guidance_scale": 4.0, "negative_prompt": "bear", "prompt": "a red fox, \u591c", "resolution": "(1152, 896)", "sampler": "dpmpp_2m_sde_gpu", "seed": "1234567890123", "steps": 30, "version": "Fooocus v2.5.5"}"#;

    /// They show as AUTOMATIC1111's do, where the whole JSON was taken for a
    /// prompt of its.
    #[test]
    fn json_parameters_are_read_by_their_generator() {
        let read = |key: &str, text: &str| from_png_text(&[(key.to_string(), text.to_string())]);
        let g = read("parameters", SWARMUI_TEXT).unwrap();
        assert_eq!((g.tool, g.prompt.as_str(), g.negative), ("SwarmUI", "a red fox, 夜", None));
        let settings =
            "Steps: 20, CFG scale: 7.0, Seed: 1, Model: OfficialStableDiffusion/sd_xl_base_1.0, Size: 1024x768";
        assert_eq!(g.settings.as_deref(), Some(settings));

        let g = read("parameters", FOOOCUS_TEXT).unwrap();
        assert_eq!((g.tool, g.prompt.as_str(), g.negative.as_deref()), ("Fooocus", "a red fox, 夜", Some("bear")));
        let settings = "Steps: 30, Sampler: dpmpp_2m_sde_gpu, CFG scale: 4.0, Seed: 1234567890123, Model: juggernautXL, Size: 1152x896";
        assert_eq!(g.settings.as_deref(), Some(settings));

        let text = r#"{"generation_mode":"sdxl_txt2img","positive_prompt":"a red fox","negative_prompt":null,"width":1024,
            "seed":7,"cfg_scale":6.5,"steps":28,"scheduler":"dpmpp_3m_k","model":{"key":"k","hash":"blake3:0","name":"Juggernaut XL v9","base":"sdxl","type":"main"}}"#;
        let g = read("invokeai_metadata", text).unwrap();
        assert_eq!((g.tool, g.prompt.as_str(), g.negative), ("InvokeAI", "a red fox", None));
        let settings = "Steps: 28, Sampler: dpmpp_3m_k, CFG scale: 6.5, Seed: 7, Model: Juggernaut XL v9";
        assert_eq!(g.settings.as_deref(), Some(settings));

        let g = read("invokeai_metadata", r#"{"model":{"model_name":"juggernautXL","base_model":"sdxl"}}"#).unwrap();
        assert_eq!(g.settings.as_deref(), Some("Model: juggernautXL"));

        // Any of it can be missing, and a prompt may start with a brace.
        assert_eq!(read("parameters", r#"{"sui_image_params": {"seed": "3"}}"#).unwrap().settings.unwrap(), "Seed: 3");
        assert_eq!(read("parameters", r#"{"sui_image_params": {}}"#), None);
        assert_eq!(read("invokeai_metadata", "{}"), None);
        let g = read("parameters", "{red|blue} fox\nSteps: 20").unwrap();
        assert_eq!((g.tool, g.prompt.as_str()), ("AUTOMATIC1111", "{red|blue} fox"));
    }

    /// Fooocus writes the comment of a JPEG as plain text into the first
    /// directory, with Pillow.
    #[test]
    fn the_exif_comments_with_json_are_read() {
        let entry = |tag: u16, kind: u16, len: usize, at: u32| {
            [&tag.to_be_bytes()[..], &kind.to_be_bytes(), &(len as u32).to_be_bytes(), &at.to_be_bytes()].concat()
        };
        let jpeg = |tiff: Vec<u8>| {
            let mut out = Vec::new();
            image::RgbImage::new(8, 8).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
            let body = [b"Exif\0\0", &tiff[..]].concat();
            let segment = [&[0xFF, 0xE1][..], &(body.len() as u16 + 2).to_be_bytes(), &body].concat();
            out.splice(2..2, segment);
            out
        };
        let head = b"MM\0*\0\0\0\x08\0\x01";
        let pillow = format!("{FOOOCUS_TEXT}\0");
        let fooocus = [&head[..], &entry(0x9286, 2, pillow.len(), 26), &[0; 4], pillow.as_bytes()].concat();
        // SwarmUI's is where it belongs, in the Exif directory.
        let comment =
            [b"UNICODE\0".to_vec(), SWARMUI_TEXT.encode_utf16().flat_map(u16::to_be_bytes).collect()].concat();
        let swarmui = [
            &head[..],
            &entry(0x8769, 4, 1, 26),
            &[0; 4],
            &[0, 1],
            &entry(0x9286, 7, comment.len(), 44),
            &[0; 4],
            &comment,
        ]
        .concat();
        let temp = crate::test_dir::TempDir::new("json-comment");
        for (tool, tiff) in [("Fooocus", fooocus), ("SwarmUI", swarmui)] {
            let path = temp.join("file.jpg");
            std::fs::write(&path, jpeg(tiff)).unwrap();
            let g = read(&path).unwrap_or_else(|| panic!("{tool}: nothing read"));
            assert_eq!((g.tool, g.prompt.as_str()), (tool, "a red fox, 夜"));
            assert_eq!(prompt_searched(&path).as_deref(), Some("aredfox夜"));
        }
        assert_eq!(from_comment(r#"{"caption": "a fox"}"#), None, "someone else's");
    }

    /// CRC-32 as PNG chunks carry it.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    #[test]
    fn png_text_after_the_image_data_is_read() {
        let mut png = Vec::new();
        image::RgbImage::new(2, 2).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        // A tEXt chunk between the image data and IEND (the last 12 bytes).
        let body = b"tEXtparameters\0a fox\nSteps: 20".to_vec();
        let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
        chunk.extend(&body);
        chunk.extend(crc32(&body).to_be_bytes());
        let at = png.len() - 12;
        png.splice(at..at, chunk);
        let temp = crate::test_dir::TempDir::new("late-text");
        let path = temp.join("file.png");
        std::fs::write(&path, &png).unwrap();
        let g = read(&path);
        assert_eq!(g.unwrap().prompt, "a fox");
        assert_eq!(prompt_searched(&path).as_deref(), Some("afox"), "the search finds what the panel shows");
        // With another text chunk before the image data (right after the
        // 8-byte signature and the 25-byte IHDR), the one after is read too.
        let body = b"tEXtSoftware\0some tool".to_vec();
        let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
        chunk.extend(&body);
        chunk.extend(crc32(&body).to_be_bytes());
        png.splice(33..33, chunk);
        std::fs::write(&path, &png).unwrap();
        let g = read(&path);
        assert_eq!(g.unwrap().prompt, "a fox");
        assert_eq!(prompt_searched(&path).as_deref(), Some("afox"));
        // Cut anywhere, it never panics.
        for n in 0..png.len() {
            std::fs::write(&path, &png[..n]).unwrap();
            let _ = searched(&path);
        }
    }

    /// The search reads a PNG only up to its pixels. Here nothing follows them,
    /// so reading on would fail.
    #[test]
    fn the_search_reads_no_pixels() {
        let temp = crate::test_dir::TempDir::new("searched-prompt");
        let path = temp.join("file.png");
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 64, 64);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk("parameters".into(), "A Red Fox\nNegative prompt: bear\nSteps: 20".into()).unwrap();
        enc.write_header().unwrap().write_image_data(&[7; 64 * 64 * 3]).unwrap();
        let pixels = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        std::fs::write(&path, &png[..pixels]).unwrap();
        // Folded for the search, and without what the picture is not of.
        assert_eq!(prompt_searched(&path).as_deref(), Some("aredfox"));

        image::RgbImage::new(2, 2).save(&path).unwrap();
        assert_eq!(searched(&path).as_deref(), Some(""), "no prompt");
        assert_eq!(searched(&temp.join("gone.png")), None);
        assert!(may_have(Path::new("a.PNG")) && may_have(Path::new("a.jpeg")) && may_have(Path::new("a.webp")));
        assert!(!may_have(Path::new("a.cr3")) && !may_have(Path::new("a")));
    }

    #[test]
    fn a_huge_prompt_is_searched_up_to_a_limit() {
        let temp = crate::test_dir::TempDir::new("huge-prompt");
        let path = temp.join("file.png");
        let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), 1, 1);
        enc.add_itxt_chunk("parameters".into(), format!("{}\nSteps: 20", "あ".repeat(SEARCHED_MAX))).unwrap();
        enc.write_header().unwrap().write_image_data(&[0]).unwrap();
        let text = prompt_searched(&path).unwrap();
        assert!(text.len() <= SEARCHED_MAX && text.len() > SEARCHED_MAX - 3, "{}", text.len());
    }

    #[test]
    fn the_exif_comment_is_read_in_either_byte_order() {
        let utf16 = |s: &str, be: bool| -> Vec<u8> {
            let mut out = b"UNICODE\0".to_vec();
            for u in s.encode_utf16() {
                out.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
            }
            out
        };
        for be in [true, false] {
            assert_eq!(decode_comment(&utf16("a duck\nSteps: 15", be)).as_deref(), Some("a duck\nSteps: 15"));
        }
        assert_eq!(decode_comment(b"ASCII\0\0\0a fox").as_deref(), Some("a fox"));
        assert_eq!(decode_comment(b"JIS\0\0\0\0\0x"), None);
        assert_eq!(decode_comment(b"short"), None);
    }

    /// Each setting has a line, also where a value has commas of its own.
    #[test]
    fn the_settings_are_split_into_lines() {
        let lines = |text: &str| a1111(text).unwrap().lines();
        let (known, rest) = lines(
            "an owl <lora:feathers:0.8>, <lora:light:1:0.5>\nSteps: 30, Sampler: DPM++ 2M, Schedule type: Karras, \
             CFG scale: 6.5, Seed: 2894017355, Size: 1024x1536, Model hash: 1a2b, Model: owls, v2, \
             Lora hashes: \"feathers: 9f8e, light: 1b2c, ink: 3d4e\", ADetailer prompt: \"a \\\"b\\\", Seed: 5\", Version: v1.10",
        );
        let want = [
            ("info.model", "owls, v2"),
            ("info.lora", "feathers 0.8\nlight 1\nink"),
            ("info.seed", "2894017355"),
            ("info.steps", "30"),
            ("info.cfg", "6.5"),
            ("info.sampler", "DPM++ 2M Karras"),
        ];
        assert_eq!(known, want.map(|(label, value)| (label, value.to_string())));
        let left = "Size: 1024x1536, Model hash: 1a2b, ADetailer prompt: \"a \\\"b\\\", Seed: 5\", Version: v1.10";
        assert_eq!(rest.as_deref(), Some(left));
        // A name that begins as another does is one of its own.
        let (known, _) =
            lines("an owl <lora:ink brush:1>\nSteps: 20, Lora hashes: \"ink brush: 1a, ink: 2b, ink: 2b\"");
        assert_eq!(known[0], ("info.lora", "ink brush 1\nink".to_string()));
        // Only a hash is known of the model, and nothing of the rest.
        let (known, rest) = lines("an owl\nSteps: 20, Model hash: 1a2b, Schedule type: Automatic, Sampler: Euler a");
        let want = [("info.model", "1a2b"), ("info.steps", "20"), ("info.sampler", "Euler a")];
        assert_eq!((known, rest), (want.map(|(label, value)| (label, value.to_string())).to_vec(), None));
        assert_eq!(lines("an owl"), (Vec::new(), None));
        // Broken text: nothing is lost, and nothing panics.
        for broken in [
            "Steps: 20, Lora hashes: \"a: 1",
            "Steps: 20,",
            "Steps:",
            "Steps: 20, 夜: \\",
            "Steps: 1, \"",
            "Steps: 1, ,: ",
        ] {
            let _ = lines(&format!("x\n{broken}"));
        }
    }

    /// A Flux workflow loads its model with another node, and LoRAs follow it.
    #[test]
    fn comfyui_names_the_model_and_its_loras() {
        let graph = r#"{
            "1": {"class_type": "UNETLoader", "inputs": {"unet_name": "flux.safetensors"}},
            "2": {"class_type": "LoraLoaderModelOnly", "inputs": {"lora_name": "ink", "strength_model": 0.5, "model": ["1", 0]}},
            "3": {"class_type": "LoraLoader", "inputs": {"lora_name": "owl", "strength_model": 1, "model": ["2", 0]}},
            "4": {"class_type": "KSamplerAdvanced", "inputs": {"noise_seed": 9, "steps": 4, "model": ["3", 0],
                  "positive": "an owl", "negative": ""}}
        }"#;
        let (lines, rest) = comfyui(graph, &IN_PNG).unwrap().lines();
        let of = |label: &str| lines.iter().find(|(l, _)| *l == label).map(|(_, v)| v.as_str());
        assert_eq!(
            (of("info.model"), of("info.lora"), of("info.seed")),
            (Some("flux.safetensors"), Some("ink 0.5\nowl 1"), Some("9"))
        );
        assert_eq!(rest, None);
    }

    #[test]
    fn novelai_keeps_its_prompt_in_the_description() {
        let text = vec![
            ("Description".to_string(), "masterpiece, cat, space".to_string()),
            ("Software".to_string(), "NovelAI".to_string()),
            (
                "Comment".to_string(),
                r#"{"steps": 50, "sampler": "k_euler_ancestral", "seed": 2253955223, "scale": 10.0, "uc": "lowres, text"}"#
                    .to_string(),
            ),
        ];
        let g = from_png_text(&text).unwrap();
        assert_eq!((g.tool, g.prompt.as_str()), ("NovelAI", "masterpiece, cat, space"));
        assert_eq!(g.negative.as_deref(), Some("lowres, text"));
        assert_eq!(g.settings.as_deref(), Some("Steps: 50, Sampler: k_euler_ancestral, Seed: 2253955223, Scale: 10.0"));
    }

    #[test]
    fn comfyui_follows_the_sampler_back_to_its_texts() {
        let graph = r#"{
            "3": {"class_type": "KSampler", "inputs": {"seed": 280823642470253, "steps": 20, "cfg": 8.0,
                  "sampler_name": "dpmpp_2m", "model": ["4", 0], "positive": ["10", 0], "negative": ["7", 0]}},
            "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "v1-5.safetensors"}},
            "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "a castle at night", "clip": ["4", 1]}},
            "9": {"class_type": "CLIPTextEncode", "inputs": {"text": "stars", "clip": ["4", 1]}},
            "10": {"class_type": "ConditioningCombine", "inputs": {"conditioning_1": ["6", 0], "conditioning_2": ["9", 0]}},
            "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "watermark, text", "clip": ["4", 1]}}
        }"#;
        let g = comfyui(graph, &IN_PNG).unwrap();
        assert_eq!(g.tool, "ComfyUI");
        assert_eq!(g.prompt, "a castle at night\nstars");
        assert_eq!(g.negative.as_deref(), Some("watermark, text"));
        assert_eq!(
            g.settings.as_deref(),
            Some("Steps: 20, Sampler: dpmpp_2m, Seed: 280823642470253, CFG: 8.0, Model: v1-5.safetensors")
        );
        // A loop in a broken graph ends.
        let looped = r#"{"1": {"inputs": {"positive": ["2", 0], "negative": ["2", 0]}},
                         "2": {"inputs": {"conditioning": ["2", 0]}}}"#;
        assert_eq!(comfyui(looped, &IN_PNG), None);
        assert_eq!(comfyui("not json", &IN_PNG), None);
    }

    #[test]
    fn a_camera_comment_is_not_a_prompt_and_cjk_reads_in_either_order() {
        // A plain caption has no settings line: not AUTOMATIC1111's.
        assert_eq!(from_comment("Family vacation"), None);
        let utf16 = |s: &str, be: bool| -> Vec<u8> {
            let mut out = b"UNICODE\0".to_vec();
            for u in s.encode_utf16() {
                out.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
            }
            out
        };
        // A prompt that starts with a CJK character (no zero byte first).
        for be in [true, false] {
            let text = "猫, 窓辺\nSteps: 20, Seed: 1";
            assert_eq!(decode_comment(&utf16(text, be)).as_deref(), Some(text), "be {be}");
        }
    }

    #[test]
    fn comfyui_follows_the_slot_and_the_saved_image_and_keeps_both_sdxl_texts() {
        // ControlNetApplyAdvanced hands positive (slot 0) and negative
        // (slot 1) on; two samplers, the saved image from the second.
        let graph = r#"{
            "1": {"class_type": "KSampler", "inputs": {"seed": 1, "steps": 10, "positive": ["5", 0], "negative": ["5", 1]}},
            "2": {"class_type": "KSampler", "inputs": {"seed": 2, "steps": 30, "positive": ["5", 0], "negative": ["5", 1]}},
            "3": {"class_type": "VAEDecode", "inputs": {"samples": ["2", 0]}},
            "4": {"class_type": "SaveImage", "inputs": {"images": ["3", 0]}},
            "5": {"class_type": "ControlNetApplyAdvanced", "inputs": {"positive": ["6", 0], "negative": ["7", 0]}},
            "6": {"class_type": "CLIPTextEncodeSDXL", "inputs": {"text_g": "a red fox", "text_l": "in snow"}},
            "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "blurry"}}
        }"#;
        let g = comfyui(graph, &IN_PNG).unwrap();
        assert_eq!(g.prompt, "a red fox\nin snow");
        assert_eq!(g.negative.as_deref(), Some("blurry"));
        assert!(g.settings.unwrap().starts_with("Steps: 30"), "the sampler of the saved image");
    }

    #[test]
    fn comfyui_names_the_checkpoint_of_the_saved_images_sampler() {
        // A base and a refiner: the saved image from the refiner, whose
        // model comes through a LoRA loader. The base's checkpoint comes
        // first in the graph.
        let graph = r#"{
            "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "base.safetensors"}},
            "2": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "refiner.safetensors"}},
            "3": {"class_type": "LoraLoader", "inputs": {"model": ["2", 0], "lora_name": "detail.safetensors"}},
            "4": {"class_type": "KSampler", "inputs": {"model": ["1", 0], "seed": 1, "positive": ["8", 0], "negative": ["9", 0]}},
            "5": {"class_type": "KSampler", "inputs": {"model": ["3", 0], "seed": 2, "positive": ["8", 0], "negative": ["9", 0]}},
            "6": {"class_type": "VAEDecode", "inputs": {"samples": ["5", 0]}},
            "7": {"class_type": "SaveImage", "inputs": {"images": ["6", 0]}},
            "8": {"class_type": "CLIPTextEncode", "inputs": {"text": "a fox"}},
            "9": {"class_type": "CLIPTextEncode", "inputs": {"text": "blurry"}}
        }"#;
        let g = comfyui(graph, &IN_PNG).unwrap();
        assert!(g.settings.unwrap().ends_with("Model: refiner.safetensors, LoRA: detail.safetensors"));
    }

    #[test]
    fn a_graph_of_shared_nodes_is_walked_once_each() {
        // 40 levels, each node linking twice to the next: 2^40 paths.
        let mut nodes = vec![r#""0": {"inputs": {"positive": ["1", 0], "negative": ["1", 0]}}"#.to_string()];
        for k in 1..40 {
            nodes.push(format!(r#""{k}": {{"inputs": {{"a": ["{n}", 0], "b": ["{n}", 0]}}}}"#, n = k + 1));
        }
        nodes.push(r#""40": {"inputs": {"text": "deep"}}"#.to_string());
        let graph = format!("{{{}}}", nodes.join(","));
        WALKED.set(0);
        let _ = comfyui(&graph, &IN_PNG);
        assert!((40..1000).contains(&WALKED.get()), "{} nodes looked at", WALKED.get());
    }

    /// A made-up graph, one long chain, deeper than the stack goes.
    #[test]
    fn a_very_long_chain_of_nodes_is_given_up_on() {
        let mut nodes = vec![
            r#""0": {"class_type": "KSampler", "inputs": {"positive": ["1", 0], "negative": ["1", 0]}}"#.to_string(),
        ];
        nodes.extend((1..200_000).map(|k| format!(r#""{k}": {{"inputs": {{"a": ["{}", 0]}}}}"#, k + 1)));
        let _ = comfyui(&format!("{{{}}}", nodes.join(",")), &IN_PNG);
    }

    #[test]
    fn shown_text_is_cut_and_jpeg_names_all_count() {
        let long = "x".repeat(SHOWN_MAX * 3);
        assert_eq!(shown(&long).chars().count(), SHOWN_MAX + 1);
        assert_eq!(shown("short"), "short");
        for e in ["jfif", "jpe", "JPG"] {
            assert!(reads_exif_comment(&std::path::PathBuf::from(format!("a.{e}"))), "{e}");
        }
    }

    #[test]
    fn a_huge_compressed_text_is_not_inflated() {
        let dir = crate::test_dir::TempDir::new("ai-meta");
        let path = dir.join("bomb.png");
        {
            let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
            let mut enc = png::Encoder::new(file, 1, 1);
            enc.set_color(png::ColorType::Grayscale);
            // 64 MB of one letter: a few kilobytes compressed.
            enc.add_ztxt_chunk("Comment".into(), "a".repeat(64 << 20)).unwrap();
            enc.add_ztxt_chunk("parameters".into(), "a cat\nSteps: 20".into()).unwrap();
            enc.write_header().unwrap().write_image_data(&[0]).unwrap();
        }
        let g = read(&path).unwrap();
        assert_eq!(g.prompt, "a cat");
    }

    /// Finds the prompt of every picture of the generators that sd-parsers
    /// keeps for its tests (scripts/corpus fetches them).
    #[test]
    #[ignore = "requires ROSIER_AI_META_ROOT (scripts/corpus)"]
    fn reads_the_corpus_pictures_of_each_generator() {
        let root = std::path::PathBuf::from(std::env::var_os("ROSIER_AI_META_ROOT").expect("ROSIER_AI_META_ROOT"));
        for (file, tool, start) in [
            ("AUTOMATIC1111/automatic1111_cropped.png", "AUTOMATIC1111", "photo of a duck"),
            ("AUTOMATIC1111/automatic1111_cropped.jpg", "AUTOMATIC1111", "photo of a duck"),
            ("NovelAI/novelai1_cropped.png", "NovelAI", "masterpiece"),
            ("Fooocus/fooocus1_cropped.png", "Fooocus", ""),
            ("InvokeAI/invokeai_imeta1.png", "InvokeAI", "digital artwork"),
            ("ComfyUI/img2img_cropped.png", "ComfyUI", ""),
            ("ComfyUI/night_evening_day_morning_cropped.png", "ComfyUI", ""),
            ("ComfyUI/noisy_latents_3_subjects_cropped.png", "ComfyUI", ""),
            ("ComfyUI/unclip_2pass_cropped.png", "ComfyUI", ""),
        ] {
            let g = read(&root.join(file)).unwrap_or_else(|| panic!("{file}: nothing read"));
            assert_eq!(g.tool, tool, "{file}");
            assert!(!g.prompt.is_empty() && g.prompt.starts_with(start), "{file}: {:?}", g.prompt);
            assert!(g.settings.is_some(), "{file}");
        }
    }
}
