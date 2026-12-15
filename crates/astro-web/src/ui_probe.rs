use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use astro_core::PipelineStep;

use crate::state::AstroStudioApp;
#[cfg(target_arch = "wasm32")]
use crate::state::{MobileTab, WorkspaceMode};

/// Read-only layout and state probe exposed on `window.__astroUi` in WASM builds
/// so automated UI tests can locate real widgets without guessing fixed pixel offsets.
#[derive(Default)]
pub struct UiProbe {
    rects: BTreeMap<String, [f32; 4]>,
    #[cfg(target_arch = "wasm32")]
    last_json: String,
}

impl UiProbe {
    pub fn begin_frame(&mut self) {
        self.rects.clear();
    }

    pub fn record_rect(&mut self, key: impl Into<String>, rect: egui::Rect) {
        self.rects.insert(
            key.into(),
            [rect.min.x, rect.min.y, rect.width(), rect.height()],
        );
    }

    #[cfg(target_arch = "wasm32")]
    pub fn build_snapshot_json(&self, app: &AstroStudioApp, is_compact: bool) -> String {
        use std::fmt::Write;

        let mut out = String::with_capacity(2048);
        let ws = match app.workspace_mode {
            WorkspaceMode::Studio => "studio",
            WorkspaceMode::JourneyGrid => "journey",
        };
        let tab = match app.mobile_tab {
            MobileTab::View => "view",
            MobileTab::Steps => "steps",
            MobileTab::Adjust => "adjust",
            MobileTab::Compare => "compare",
            MobileTab::Journey => "journey",
        };

        let _ = write!(
            out,
            "{{\"isCompact\":{},\"workspaceMode\":\"{}\",\"mobileTab\":\"{}\",\"activeStep\":{},\"activeStepName\":\"{}\",\"stfEnabled\":{},\"stfLinked\":{},\"gpuStfActive\":{},\"liveFinishing\":{},\"ready\":{},\"enabled\":{{",
            is_compact,
            ws,
            tab,
            app.active_step.number(),
            json_escape(app.active_step.name()),
            app.params.stf.enabled,
            app.params.stf.linked,
            app.should_apply_stf_on_gpu(),
            app.is_live_gpu_finishing_active(),
            app.ready_notified,
        );

        let mut first = true;
        for step in PipelineStep::ACTIVE_CURRENT {
            if step.number() >= 3 {
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(
                    out,
                    "\"{}\":{}",
                    step.number(),
                    app.params.is_step_enabled(step)
                );
            }
        }

        out.push_str("},\"rects\":{");
        for (idx, (k, r)) in self.rects.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "\"{}\":[{:.1},{:.1},{:.1},{:.1}]",
                json_escape(k),
                r[0],
                r[1],
                r[2],
                r[3]
            );
        }
        out.push_str("}}");
        out
    }

    pub fn publish_app(app: &mut AstroStudioApp, is_compact: bool) {
        #[cfg(target_arch = "wasm32")]
        {
            let json = app.ui_probe.build_snapshot_json(app, is_compact);
            if json == app.ui_probe.last_json {
                return;
            }
            if let Some(window) = web_sys::window()
                && let Ok(parsed) = js_sys::JSON::parse(&json)
                && js_sys::Reflect::set(&window, &"__astroUi".into(), &parsed).is_ok()
            {
                app.ui_probe.last_json = json;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (app, is_compact);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn json_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}
