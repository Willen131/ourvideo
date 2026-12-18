#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod actions;
mod ae_state;
mod ae_timeline;
mod effect_controls_panel;
mod graph_editor;
mod icons;
mod project_panel;
mod scrub;
mod side_panels;
mod theme;
mod topbar;
mod canvas;
mod edit;
mod runtime;
mod studio;
#[cfg(test)]
mod tests;
use edit::*;
use ourvideo_core::*;
use ourvideo_engine::{EngineConfig, OfxPluginInfo, RenderEngine};
use ourvideo_interchange as io;
use runtime::*;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use studio::*;
fn uid() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn icon(bytes: &[u8]) -> image::ImageResult<egui::IconData> {
    let png = image::load_from_memory(bytes)?.into_rgba8();
    Ok(egui::IconData {
        width: png.width(),
        height: png.height(),
        rgba: png.into_raw(),
    })
}
fn main() -> anyhow::Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .try_init();
    let mut args = std::env::args_os().skip(1);
    let mut port = std::env::var("OURVIDEO_CONTROL_PORT").unwrap_or_else(|_| "47010".into());
    let mut scenario = ae_state::SnapshotScenario::Default;
    let (mut project, mut snapshot) = (None, None);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("Missing value for {arg:?}"))?;
        match arg.to_str() {
            Some("--project") => project = Some(PathBuf::from(value)),
            Some("--control-port") => port = value.to_string_lossy().into_owned(),
            Some("--snapshot-png") => snapshot = Some(PathBuf::from(value)),
            Some("--snapshot-scenario") => scenario = ae_state::SnapshotScenario::from_str(&value.to_string_lossy()).ok_or_else(|| anyhow::anyhow!("Unknown snapshot scenario {value:?}"))?,
            _ => anyhow::bail!("Unknown argument {arg:?}"),
        }
    }
    let port = port.parse::<u16>()?;
    let scene = match &project {
        Some(p) if p.exists() => load(p)?,
        Some(p) => SceneIr::new_default(p.file_stem().unwrap_or_default().to_string_lossy()),
        None => starter_for(scenario),
    };
    let large = icon(include_bytes!("../../../assets/branding/ourvideo-256.png"))?;
    let small = icon(include_bytes!("../../../assets/branding/ourvideo-32.png"))?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1520., 954.])
            .with_min_inner_size([1060., 700.])
            .with_icon(if large.width >= 256 { large } else { small }),
        ..Default::default()
    };
    let result = Arc::new(parking_lot::Mutex::new(
        snapshot
            .as_ref()
            .map(|_| "Screenshot was not captured".to_string()),
    ));
    let report = result.clone();
    eframe::run_native(
        "OurVideo",
        options,
        Box::new(move |cc| {
            let rt = if let Some(state) = cc.wgpu_render_state.as_ref() {
                Runtime::new_with_wgpu(scene,port,state.device.clone(),state.queue.clone(),state.adapter.get_info().name,state.renderer.clone())?
            } else { Runtime::new(scene, port, cc.egui_ctx.clone())? };
            Ok(Box::new(Studio::new(
                &cc.egui_ctx,
                rt,
                project,
                snapshot,
                report,scenario,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(e) = result.lock().take() {
        anyhow::bail!("{e}")
    }
    Ok(())
}
