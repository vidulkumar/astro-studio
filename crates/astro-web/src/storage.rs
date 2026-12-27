//! Lightweight browser `localStorage` persistence for experience mode and per-image edit recipes.
//! Raw image buffers stay strictly in memory / OPFS to avoid localStorage quota issues.

use astro_core::{PipelineParams, PipelineStep, PresetId};
use serde::{Deserialize, Serialize};

use crate::state::EditorExperience;
use crate::theme::ThemePreset;

#[cfg(target_arch = "wasm32")]
const MODE_PREF_KEY: &str = "astro_studio_mode_v1";
#[cfg(target_arch = "wasm32")]
const THEME_PREF_KEY: &str = "astro_studio_theme_v1";
#[cfg(target_arch = "wasm32")]
const RECIPE_PREFIX: &str = "astro_studio_recipe_v1:";
pub const RECIPE_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedRecipe {
    pub schema_version: u32,
    pub image_name: String,
    pub image_dims: [u32; 2],
    pub params: PipelineParams,
    pub active_preset: Option<PresetId>,
    pub active_step: PipelineStep,
    pub auto_synced_steps_list: Vec<u8>,
    pub auto_synced_steps: [bool; 18],
}

impl Default for SavedRecipe {
    fn default() -> Self {
        Self {
            schema_version: RECIPE_SCHEMA_VERSION,
            image_name: String::new(),
            image_dims: [0, 0],
            params: PipelineParams::default(),
            active_preset: None,
            active_step: PipelineStep::AutoStretch,
            auto_synced_steps_list: Vec::new(),
            auto_synced_steps: [false; 18],
        }
    }
}

impl SavedRecipe {
    pub fn from_bools(auto: &[bool; 18]) -> Vec<u8> {
        auto.iter()
            .enumerate()
            .filter_map(|(idx, &on)| on.then_some(idx as u8))
            .collect()
    }
}

#[cfg(target_arch = "wasm32")]
fn recipe_key(image_name: &str) -> String {
    let clean: String = image_name
        .chars()
        .take(72)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!("{RECIPE_PREFIX}{clean}")
}

#[cfg(target_arch = "wasm32")]
fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

pub fn load_mode_pref() -> Option<EditorExperience> {
    #[cfg(target_arch = "wasm32")]
    {
        let st = local_storage()?;
        match st.get_item(MODE_PREF_KEY).ok().flatten()?.as_str() {
            "beginner" => Some(EditorExperience::Beginner),
            "advanced" => Some(EditorExperience::Advanced),
            _ => None,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

pub fn save_mode_pref(mode: EditorExperience) {
    #[cfg(target_arch = "wasm32")]
    if let Some(st) = local_storage() {
        let val = match mode {
            EditorExperience::Beginner => "beginner",
            EditorExperience::Advanced => "advanced",
        };
        let _ = st.set_item(MODE_PREF_KEY, val);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = mode;
}

pub fn load_theme_pref() -> Option<ThemePreset> {
    #[cfg(target_arch = "wasm32")]
    {
        let st = local_storage()?;
        match st.get_item(THEME_PREF_KEY).ok().flatten()?.as_str() {
            "neutral" => Some(ThemePreset::HighContrastSlate),
            "copper" => Some(ThemePreset::ObservatoryDark),
            "night" => Some(ThemePreset::NightVisionRed),
            _ => None,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

pub fn save_theme_pref(preset: ThemePreset) {
    #[cfg(target_arch = "wasm32")]
    if let Some(st) = local_storage() {
        let val = match preset {
            ThemePreset::HighContrastSlate => "neutral",
            ThemePreset::ObservatoryDark => "copper",
            ThemePreset::NightVisionRed => "night",
        };
        let _ = st.set_item(THEME_PREF_KEY, val);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = preset;
}

pub fn save_recipe(recipe: &SavedRecipe) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(st) = local_storage() else {
            return Err("browser localStorage unavailable".to_owned());
        };
        let json = serde_json::to_string(recipe).map_err(|e| e.to_string())?;
        st.set_item(&recipe_key(&recipe.image_name), &json)
            .map_err(|_| "localStorage quota exceeded".to_owned())?;
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = recipe;
        Ok(())
    }
}

pub fn is_recipe_compatible(recipe: &SavedRecipe, image_name: &str, width: u32, height: u32) -> bool {
    recipe.schema_version == RECIPE_SCHEMA_VERSION
        && recipe.image_name == image_name
        && !recipe.params.enabled_processing_steps().is_empty()
        && (recipe.image_dims == [0, 0] || recipe.image_dims == [width, height])
}

pub fn load_recipe(image_name: &str) -> Option<SavedRecipe> {
    #[cfg(target_arch = "wasm32")]
    {
        let st = local_storage()?;
        let raw = st.get_item(&recipe_key(image_name)).ok().flatten()?;
        let mut recipe = serde_json::from_str::<SavedRecipe>(&raw).ok()?;
        if recipe.schema_version != RECIPE_SCHEMA_VERSION {
            return None;
        }
        if !recipe.auto_synced_steps_list.is_empty() {
            recipe.auto_synced_steps = [false; 18];
            for &idx in &recipe.auto_synced_steps_list {
                if usize::from(idx) < 18 {
                    recipe.auto_synced_steps[usize::from(idx)] = true;
                }
            }
        }
        Some(recipe)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = image_name;
        None
    }
}

pub fn clear_recipe(image_name: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(st) = local_storage() {
        let _ = st.remove_item(&recipe_key(image_name));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = image_name;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_recipe(image_name: &str, dims: [u32; 2]) -> SavedRecipe {
        let mut params = PipelineParams::clean_start(true);
        params.scnr.enabled = true;
        SavedRecipe {
            schema_version: RECIPE_SCHEMA_VERSION,
            image_name: image_name.to_owned(),
            image_dims: dims,
            params,
            ..SavedRecipe::default()
        }
    }

    #[test]
    fn recipe_compatibility_checks_schema_name_dims_and_enabled_steps() {
        let long_prefix = "a".repeat(72);
        let name_a = format!("{long_prefix}_frame_A.fits");
        let name_b = format!("{long_prefix}_frame_B.fits");

        let valid = sample_recipe(&name_a, [2000, 1000]);
        assert!(is_recipe_compatible(&valid, &name_a, 2000, 1000));

        // Legacy/unspecified [0, 0] dims remain compatible when schema/name/steps match.
        let any_dims = sample_recipe(&name_a, [0, 0]);
        assert!(is_recipe_compatible(&any_dims, &name_a, 2000, 1000));

        // schema_version mismatch rejected.
        let mut wrong_schema = valid.clone();
        wrong_schema.schema_version = RECIPE_SCHEMA_VERSION - 1;
        assert!(!is_recipe_compatible(&wrong_schema, &name_a, 2000, 1000));

        // image_name collision past the 72-char key prefix rejected.
        assert!(!is_recipe_compatible(&valid, &name_b, 2000, 1000));

        // Dimensions mismatch rejected.
        assert!(!is_recipe_compatible(&valid, &name_a, 1920, 1080));

        // Empty enabled processing steps rejected.
        let mut no_steps = valid;
        no_steps.params = PipelineParams::clean_start(true);
        assert!(!is_recipe_compatible(&no_steps, &name_a, 2000, 1000));
    }
}
