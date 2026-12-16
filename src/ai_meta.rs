//! The prompt an AI image generator wrote into its picture: AUTOMATIC1111
//! and Forge (PNG text "parameters", or the Exif user comment of a JPEG or
//! WebP), ComfyUI (PNG text "prompt", its node graph) and NovelAI (PNG text
//! "Description" and "Comment"). Read only, for the info panel.

use std::path::Path;

/// What made a picture and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generation {
    /// "AUTOMATIC1111", "ComfyUI" or "NovelAI".
    pub tool: &'static str,
    pub prompt: String,
    pub negative: Option<String>,
    /// Steps, sampler, seed and the like, on one line.
    pub settings: Option<String>,
}

/// The generation of the picture at `path`, if a generator wrote one.
pub fn read(path: &Path) -> Option<Generation> {
    let ext = crate::media::ext_lower(path)?;
    match ext.as_str() {
        "png" => from_png_text(&png_text(path)?),
        "jpg" | "jpeg" | "webp" => a1111(&user_comment(path)?),
        _ => None,
    }
}

/// A PNG's text chunks (tEXt, zTXt and iTXt), keyword and text.
fn png_text(path: &Path) -> Option<Vec<(String, String)>> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let reader = png::Decoder::new(file).read_info().ok()?;
    let info = reader.info();
    let mut out: Vec<(String, String)> =
        info.uncompressed_latin1_text.iter().map(|t| (t.keyword.clone(), t.text.clone())).collect();
    for t in &info.compressed_latin1_text {
        if let Ok(text) = t.get_text() {
            out.push((t.keyword.clone(), text));
        }
    }
    for t in &info.utf8_text {
        if let Ok(text) = t.get_text() {
            out.push((t.keyword.clone(), text));
        }
    }
    Some(out)
}

fn from_png_text(text: &[(String, String)]) -> Option<Generation> {
    let get = |k: &str| text.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    if let Some(p) = get("parameters") {
        return a1111(p);
    }
    if get("Software") == Some("NovelAI") {
        return novelai(get("Description")?, get("Comment"));
    }
    comfyui(get("prompt")?)
}

/// The Exif user comment of a JPEG or WebP, as text: AUTOMATIC1111 writes
/// its parameters there in UTF-16 after "UNICODE\0".
fn user_comment(path: &Path) -> Option<String> {
    let exif = crate::exif::read_lenient(path)?;
    let field = exif.get_field(exif::Tag::UserComment, exif::In::PRIMARY)?;
    let exif::Value::Undefined(bytes, _) = &field.value else { return None };
    decode_comment(bytes)
}

fn decode_comment(bytes: &[u8]) -> Option<String> {
    let (code, body) = bytes.split_at_checked(8)?;
    let text = match code {
        b"UNICODE\0" => {
            // Big-endian as A1111 writes it, little-endian from some tools:
            // the zero byte of ASCII text says which.
            let be = body.first() == Some(&0);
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

/// "prompt\nNegative prompt: …\nSteps: 20, Sampler: …": the prompt and
/// negative may run over several lines; the settings are the last line
/// that starts with "Steps:".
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
    Some(Generation {
        tool: "NovelAI",
        prompt: description.trim().to_string(),
        negative: field("uc").map(plain).filter(|n| !n.is_empty()),
        settings: (!settings.is_empty()).then(|| settings.join(", ")),
    })
}

/// A JSON value as text: a string without its quotes.
fn plain(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.trim().to_string(),
        v => v.to_string(),
    }
}

/// ComfyUI's graph: the sampler's positive and negative inputs, followed
/// back to the text they were encoded from, and its settings.
fn comfyui(graph: &str) -> Option<Generation> {
    let g: serde_json::Value = serde_json::from_str(graph).ok()?;
    let nodes = g.as_object()?;
    let sampler = nodes.values().find(|n| {
        let i = &n["inputs"];
        i.get("positive").is_some() && i.get("negative").is_some()
    })?;
    let inputs = &sampler["inputs"];
    let prompt = text_of(nodes, &inputs["positive"], 0).join("\n");
    let negative = text_of(nodes, &inputs["negative"], 0).join("\n");
    let mut settings = Vec::new();
    for (label, key) in [("Steps", "steps"), ("Sampler", "sampler_name"), ("Seed", "seed"), ("CFG", "cfg")] {
        if let Some(v) = inputs.get(key).filter(|v| !v.is_array() && !v.is_null()) {
            settings.push(format!("{label}: {}", plain(v)));
        }
    }
    let model = nodes.values().find_map(|n| n["inputs"].get("ckpt_name").filter(|v| v.is_string()).map(plain));
    settings.extend(model.map(|m| format!("Model: {m}")));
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

/// The texts a link (["node id", slot]) leads back to: a text input
/// itself, or through nodes that combine or edit conditioning.
fn text_of(nodes: &serde_json::Map<String, serde_json::Value>, link: &serde_json::Value, depth: usize) -> Vec<String> {
    if depth > 16 {
        return Vec::new();
    }
    if let Some(s) = link.as_str() {
        return if s.trim().is_empty() { Vec::new() } else { vec![s.trim().to_string()] };
    }
    let Some(id) =
        link.get(0).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string())))
    else {
        return Vec::new();
    };
    let Some(inputs) = nodes.get(&id).and_then(|n| n["inputs"].as_object()) else { return Vec::new() };
    // An encoder's own text first ("text", or SDXL's "text_g" and "text_l").
    for key in ["text", "text_g", "text_l", "prompt"] {
        if let Some(v) = inputs.get(key) {
            let found = text_of(nodes, v, depth + 1);
            if !found.is_empty() {
                return found;
            }
        }
    }
    // Otherwise every linked input, in order: conditioning combined or
    // set on areas.
    let mut keys: Vec<&String> = inputs.keys().filter(|k| inputs[*k].is_array()).collect();
    keys.sort();
    let mut out: Vec<String> = Vec::new();
    for k in keys {
        for t in text_of(nodes, &inputs[k], depth + 1) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let g = comfyui(graph).unwrap();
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
        assert_eq!(comfyui(looped), None);
        assert_eq!(comfyui("not json"), None);
    }

    /// Every picture of the generators sd-parsers keeps for its tests
    /// (scripts/corpus fetches them): each one's prompt is found.
    #[test]
    #[ignore = "requires ROSIER_AI_META_ROOT (scripts/corpus)"]
    fn reads_the_corpus_pictures_of_each_generator() {
        let root = std::path::PathBuf::from(std::env::var_os("ROSIER_AI_META_ROOT").expect("ROSIER_AI_META_ROOT"));
        for (file, tool, start) in [
            ("AUTOMATIC1111/automatic1111_cropped.png", "AUTOMATIC1111", "photo of a duck"),
            ("AUTOMATIC1111/automatic1111_cropped.jpg", "AUTOMATIC1111", "photo of a duck"),
            ("NovelAI/novelai1_cropped.png", "NovelAI", "masterpiece"),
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
