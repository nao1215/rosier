//! The prompts of generated pictures as the search compares them.

use std::path::Path;

use crate::query::{Made, Setting, fold};
use rosier_media::ai_meta::Generation;

/// The most bytes of a prompt that are searched. Real ones are far shorter, and
/// a file made to be large does not fill the memory.
const SEARCHED_MAX: usize = 64 << 10;

/// The prompt and settings of the picture or video at `path` (`query::Made`), empty without
/// any. None when the file cannot be opened now.
pub fn searched(path: &Path) -> Option<String> {
    rosier_media::ai_meta::read_quickly(path).ok().map(|made_by| made_by.as_ref().map_or_default(of))
}

/// What the search compares of `made_by`, which is the prompt and each setting it knows by a
/// name.
fn of(made_by: &Generation) -> String {
    let mut at = made_by.prompt.len().min(SEARCHED_MAX);
    while !made_by.prompt.is_char_boundary(at) {
        at -= 1;
    }
    let mut made = Made::new(fold(&made_by.prompt[..at]));
    for (label, value) in made_by.lines().0 {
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
    // A file may be known by it where the name is known too.
    let more = [("Model hash", Setting::Model), ("Size", Setting::Size)];
    for (setting, value) in more.into_iter().filter_map(|(name, setting)| Some((setting, made_by.setting(name)?))) {
        made.add(setting, &value);
    }
    made.text()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;

    fn generation(prompt: &str, settings: &str) -> Generation {
        Generation { prompt: prompt.into(), settings: Some(settings.into()), ..Default::default() }
    }

    #[test]
    fn files_are_found_by_their_prompt_and_settings() {
        let folder =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/generated");
        for (file, size) in
            [("comfyui.webp", "128x96"), ("comfyui.mp4", "128x96"), ("easy.png", "64x64"), ("easy.jpg", "64x64")]
        {
            let made = searched(&folder.join(file)).unwrap();
            let query = format!("owl model:owl lora:feathers seed:774411 steps:20-30 cfg:6.5 size:{size}");
            assert!(Query::new(&query, true).matches_either("", &made), "{file}: {made:?}");
        }
        assert_eq!(searched(&folder.join("gone.png")), None);
    }

    /// A LoRA whose name ends in a number is found by all of it, its strength known or not.
    #[test]
    fn a_lora_with_a_number_in_its_name_is_found() {
        for (prompt, settings) in
            [("x", "Steps: 20, Lora hashes: \"Style 2: abc123\""), ("x <lora:Style 2:0.7>", "Steps: 20")]
        {
            let made = of(&generation(prompt, settings));
            for word in ["lora:style2", "lora:style"] {
                assert!(Query::new(word, true).matches_either("", &made), "{word} in {prompt}");
            }
        }
    }

    #[test]
    fn a_huge_prompt_is_searched_up_to_a_limit() {
        let made = of(&generation(&"あ".repeat(SEARCHED_MAX), "Steps: 20"));
        let text = made.split(['\n', '\u{1F}']).next().unwrap();
        assert!(text.len() <= SEARCHED_MAX && text.len() > SEARCHED_MAX - 3, "{}", text.len());
    }
}
