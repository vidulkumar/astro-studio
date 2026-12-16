//! Lightweight browser `localStorage` persistence for experience mode and per-image edit recipes.
//! Raw image buffers stay strictly in memory / OPFS to avoid localStorage quota issues.

use astro_core::{PipelineParams, PipelineStep, PresetId};
use serde::{Deserialize, Serialize};

use crate::state::EditorExperience;

const MODE_PREF_KEY: &str = "astro_studio_mode_v1";
const RECIPE_PREFIX: &str = "astro_studio_recipe_v1:";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedRecipe {
    pub image_name: String,
    pub params: PipelineParams,
    pub active_preset: Option<PresetId>,
    pub active_step: PipelineStep,
    #[serde(default)]
    pub auto_synced_steps: [bool; 18],
}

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

pub fn save_recipe(recipe: &SavedRecipe) {
    #[cfg(target_arch = "wasm32")]
    if let Some(st) = local_storage()
        && let Ok(json) = serde_json::to_string(recipe)
    {
        let _ = st.set_item(&recipe_key(&recipe.image_name), &json);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = recipe;
}

pub fn load_recipe(image_name: &str) -> Option<SavedRecipe> {
    #[cfg(target_arch = "wasm32")]
    {
        let st = local_storage()?;
        let raw = st.get_item(&recipe_key(image_name)).ok().flatten()?;
        serde_json::from_str::<SavedRecipe>(&raw).ok()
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
