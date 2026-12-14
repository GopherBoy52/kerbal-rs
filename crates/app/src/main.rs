//! `kerbal-app`: Bevy front end. Phase 1b-1: searchable part list and details.
//! Models and textures come later (1b-2..1b-4) and will load only on click.

mod browse;

use std::path::PathBuf;
use std::process::ExitCode;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use clap::Parser;
use gamedata::{Catalog, LoadOptions, PartInfo, Source};

use browse::{PartIndex, definitions_of};

// Same lookup as the `kerbal` CLI: --ksp, then $KSP_ROOT, then the Steam path.
#[cfg(windows)]
const DEFAULT_KSP: Option<&str> =
    Some(r"C:\Program Files (x86)\Steam\steamapps\common\Kerbal Space Program");
#[cfg(not(windows))]
const DEFAULT_KSP: Option<&str> = None;

/// Browse the parts in your KSP GameData.
#[derive(Parser)]
#[command(name = "kerbal-app", version)]
struct Args {
    /// KSP install folder (or its GameData). Defaults to $KSP_ROOT, then the Steam path on Windows.
    #[arg(long)]
    ksp: Option<PathBuf>,

    /// Parse every .cfg instead of using ModuleManager's cache (no MM patches applied).
    #[arg(long)]
    raw: bool,

    /// Localization language.
    #[arg(long, default_value = "en-us")]
    lang: String,
}

#[derive(Resource)]
struct Browser {
    catalog: Catalog,
    index: PartIndex,
    query: String,
    /// Indices into `catalog.parts` matching `query`, in display order.
    shown: Vec<usize>,
    selected: Option<usize>,
    focus_search: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let Some(ksp) = args
        .ksp
        .or_else(|| std::env::var_os("KSP_ROOT").map(PathBuf::from))
        .or_else(|| DEFAULT_KSP.map(PathBuf::from))
    else {
        eprintln!("error: pass --ksp <folder> or set KSP_ROOT");
        return ExitCode::FAILURE;
    };

    // Text configs load up front (tens of ms); models and textures will be lazy.
    let opts = LoadOptions {
        force_raw: args.raw,
        language: args.lang,
    };
    let catalog = match gamedata::load(&ksp, &opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let index = PartIndex::new(&catalog.parts, &catalog.stats.duplicate_parts);
    let shown = index.filter("");
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "kerbal-rs: parts".into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .insert_resource(Browser {
            catalog,
            index,
            query: String::new(),
            shown,
            selected: None,
            focus_search: true,
        })
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(EguiPrimaryContextPass, browser_ui)
        .run();
    ExitCode::SUCCESS
}

fn browser_ui(mut contexts: EguiContexts, mut b: ResMut<Browser>) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut root = egui::Ui::new(
        ctx.clone(),
        "root".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let b = &mut *b;

    egui::Panel::top("summary").show(&mut root, |ui| {
        ui.label(summary(&b.catalog));
    });

    egui::Panel::left("parts")
        .resizable(true)
        .default_size(380.0)
        .show(&mut root, |ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut b.query)
                    .hint_text("Search name, title or manufacturer")
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut b.focus_search) {
                edit.request_focus();
            }
            if edit.changed() {
                b.shown = b.index.filter(&b.query);
            }
            ui.label(format!(
                "{} of {} shown",
                b.shown.len(),
                b.catalog.parts.len()
            ));
            ui.separator();

            let row_height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                row_height,
                b.shown.len(),
                |ui, rows| {
                    for row in rows {
                        let i = b.shown[row];
                        let p = &b.catalog.parts[i];
                        let text = if b.index.is_duplicate(p) {
                            format!("⚠ {}", p.title)
                        } else {
                            p.title.clone()
                        };
                        let resp = ui
                            .selectable_label(b.selected == Some(i), text)
                            .on_hover_text(&p.name);
                        if resp.clicked() {
                            b.selected = Some(i);
                        }
                    }
                },
            );
        });

    egui::CentralPanel::default().show(&mut root, |ui| match b.selected {
        Some(i) => {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| details(ui, &b.catalog.parts, &b.index, i));
        }
        None => {
            ui.label("Select a part.");
        }
    });
    Ok(())
}

fn summary(cat: &Catalog) -> String {
    let s = &cat.stats;
    let source = match s.source {
        Source::ModuleManagerCache => "ModuleManager cache",
        Source::RawCfgFiles => "raw .cfg scan",
    };
    format!(
        "{} parts · {} duplicate names · {} warnings · loaded in {} ms ({source}) · {}",
        cat.parts.len(),
        s.duplicate_parts.len(),
        s.warnings.len(),
        s.elapsed.as_millis(),
        cat.gamedata.display(),
    )
}

fn details(ui: &mut egui::Ui, parts: &[PartInfo], index: &PartIndex, i: usize) {
    let p = &parts[i];
    ui.heading(&p.title);
    ui.add_space(4.0);

    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "—".into());
    let num = |v: Option<f64>| v.map_or_else(|| "—".into(), |x| x.to_string());
    egui::Grid::new("details")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            let mut row = |k: &str, v: String| {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            };
            row("Name", p.name.clone());
            row("Manufacturer", opt(&p.manufacturer));
            row("Category", opt(&p.category));
            // cfg mass is tonnes; shown as written.
            row("Mass (t)", num(p.mass_t));
            row("Cost", num(p.cost));
            row("Tech", opt(&p.tech_required));
            row("Source", p.source.clone());
        });

    ui.add_space(8.0);
    list(ui, "Models", &p.models);
    list(ui, "Modules", &p.modules);

    if index.is_duplicate(p) {
        ui.add_space(8.0);
        ui.label(egui::RichText::new("⚠ Name defined more than once").strong());
        ui.label("Which copy KSP uses is not known yet. All definitions, in load order:");
        for d in definitions_of(parts, p) {
            let here = if std::ptr::eq(d, p) {
                "  ← this one"
            } else {
                ""
            };
            ui.monospace(format!("{}{here}", d.source));
        }
    }
}

fn list(ui: &mut egui::Ui, heading: &str, items: &[String]) {
    ui.label(egui::RichText::new(format!("{heading} ({})", items.len())).strong());
    for item in items {
        ui.monospace(item);
    }
    ui.add_space(4.0);
}
