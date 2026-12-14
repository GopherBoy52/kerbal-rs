use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use gamedata::{Catalog, LoadOptions, Source};

mod model;

#[cfg(windows)]
const DEFAULT_KSP: Option<&str> =
    Some(r"C:\Program Files (x86)\Steam\steamapps\common\Kerbal Space Program");
#[cfg(not(windows))]
const DEFAULT_KSP: Option<&str> = None;

/// Load your KSP GameData without starting KSP.
#[derive(Parser)]
#[command(name = "kerbal", version)]
struct Cli {
    /// KSP install folder (or its GameData). Defaults to $KSP_ROOT, then the Steam path on Windows.
    #[arg(long, global = true)]
    ksp: Option<PathBuf>,

    /// Parse every .cfg instead of using ModuleManager's cache (no MM patches applied).
    #[arg(long, global = true)]
    raw: bool,

    /// Localization language.
    #[arg(long, global = true, default_value = "en-us")]
    lang: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load everything and print timing and counts.
    Scan,
    /// Search parts by name or title.
    Search { query: String },
    /// Show one part's details.
    Part { name: String },
    /// List config parse warnings.
    Warnings,
    /// List part names defined more than once, with every file that defines each.
    Duplicates,
    /// Parse a part's .mu model(s) and print the transform tree, meshes and materials.
    /// Also accepts a path to a .mu file, which skips the GameData load.
    Model { part: String },
    /// Parse every .mu file under GameData and report failures, per-version counts and timing.
    Models,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if let Command::Model { part } = &cli.command
        && part.to_ascii_lowercase().ends_with(".mu")
    {
        let path = Path::new(part);
        return model::print_file(path, &path.display().to_string());
    }

    let Some(ksp) = cli
        .ksp
        .clone()
        .or_else(|| std::env::var_os("KSP_ROOT").map(PathBuf::from))
        .or_else(|| DEFAULT_KSP.map(PathBuf::from))
    else {
        eprintln!("error: pass --ksp <folder> or set KSP_ROOT");
        return ExitCode::FAILURE;
    };

    if let Command::Models = cli.command {
        return match gamedata::locate_gamedata(&ksp) {
            Ok(gd) => {
                let report = model::sweep(&gd);
                print!("{report}");
                if report.failures.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let opts = LoadOptions {
        force_raw: cli.raw,
        language: cli.lang.clone(),
    };
    let cat = match gamedata::load(&ksp, &opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    match cli.command {
        Command::Scan => print_scan(&cat),
        Command::Search { query } => {
            let hits = cat.search(&query);
            for p in &hits {
                println!("{:<40} {}", p.name, p.title);
            }
            eprintln!(
                "{} match(es) in {} ms",
                hits.len(),
                cat.stats.elapsed.as_millis()
            );
        }
        Command::Part { name } => match cat.part(&name) {
            Some(p) => print_part(p),
            None => {
                eprintln!("no part named '{name}' (try `kerbal search {name}`)");
                return ExitCode::FAILURE;
            }
        },
        Command::Warnings => {
            for w in &cat.stats.warnings {
                println!("{}: {}", w.file, w.warning);
            }
            eprintln!("{} warning(s)", cat.stats.warnings.len());
        }
        Command::Model { part } => match cat.part(&part) {
            Some(p) => return model::print_part(&cat, p),
            None => {
                eprintln!("no part named '{part}' (try `kerbal search {part}`)");
                return ExitCode::FAILURE;
            }
        },
        // Handled before the catalog load.
        Command::Models => {}
        Command::Duplicates => {
            let dups = cat.duplicates();
            for (name, defs) in &dups {
                // Paths are often too long for a fixed column, so the title goes
                // on the name line. A definition whose title differs gets its own.
                let title = defs.first().map_or("", |p| p.title.as_str());
                println!("{name}  \"{title}\"  ({} definitions)", defs.len());
                for p in defs {
                    if p.title == title {
                        println!("  {}", p.source);
                    } else {
                        println!("  {}  \"{}\"", p.source, p.title);
                    }
                }
            }
            eprintln!(
                "{} duplicate name(s); `kerbal part <name>` shows the first definition",
                dups.len()
            );
        }
    }
    ExitCode::SUCCESS
}

fn print_scan(cat: &Catalog) {
    let s = &cat.stats;
    let source = match s.source {
        Source::ModuleManagerCache => {
            "ModuleManager cache (patched configs from your last game launch)"
        }
        Source::RawCfgFiles => "raw .cfg files (ModuleManager patches not applied)",
    };
    println!("GameData: {}", cat.gamedata.display());
    println!("Source:   {source}");
    println!(
        "Read:     {} file(s), {:.1} MB",
        s.files_read,
        s.bytes_read as f64 / 1_048_576.0
    );
    println!(
        "Parts:    {} ({} duplicate name(s))",
        cat.parts.len(),
        s.duplicate_parts.len()
    );
    println!("Strings:  {} localized", cat.localization.len());
    println!(
        "Warnings: {} (run `kerbal warnings` to list)",
        s.warnings.len()
    );
    println!("Time:     {} ms", s.elapsed.as_millis());
}

fn print_part(p: &gamedata::PartInfo) {
    let opt = |o: &Option<String>| o.clone().unwrap_or_else(|| "-".into());
    let num = |o: Option<f64>| o.map_or_else(|| "-".into(), |v| v.to_string());
    println!("{}  ({})", p.title, p.name);
    println!("  manufacturer: {}", opt(&p.manufacturer));
    println!("  category:     {}", opt(&p.category));
    println!("  mass:         {} t", num(p.mass_t));
    println!("  cost:         {}", num(p.cost));
    println!("  tech:         {}", opt(&p.tech_required));
    println!("  source:       {}", p.source);
    for m in &p.models {
        println!("  model:        {m}");
    }
    for m in &p.modules {
        println!("  module:       {m}");
    }
}
