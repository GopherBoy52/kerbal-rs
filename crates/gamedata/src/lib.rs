//! Loads configs from a KSP `GameData` folder and builds a part catalog.
//!
//! Two sources:
//! * **ModuleManager cache** (`GameData/ModuleManager.ConfigCache`): one file
//!   holding every config after ModuleManager patches, as of the last time the
//!   real game launched. Fastest, and matches what the game actually used.
//! * **Raw scan**: every `*.cfg` under GameData, parsed in parallel. Used when
//!   there's no cache or `force_raw` is set. ModuleManager patches are NOT
//!   applied in this mode.
//!
//! This crate only ever reads from the KSP install.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ksp_cfg::{ConfigNode, ParseWarning};
use rayon::prelude::*;

pub const MM_CACHE_FILE: &str = "ModuleManager.ConfigCache";

#[derive(Debug)]
pub enum LoadError {
    GameDataNotFound(PathBuf),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::GameDataNotFound(p) => write!(
                f,
                "no GameData folder found at '{}' (pass the KSP install folder or GameData itself)",
                p.display()
            ),
            LoadError::Io { path, source } => write!(f, "reading '{}': {source}", path.display()),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Io { source, .. } => Some(source),
            LoadError::GameDataNotFound(_) => None,
        }
    }
}

/// Accepts either the KSP install folder or its `GameData` folder.
pub fn locate_gamedata(path: &Path) -> Result<PathBuf, LoadError> {
    if path.is_dir()
        && path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("GameData"))
    {
        return Ok(path.to_path_buf());
    }
    let gd = path.join("GameData");
    if gd.is_dir() {
        Ok(gd)
    } else {
        Err(LoadError::GameDataNotFound(path.to_path_buf()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ModuleManagerCache,
    RawCfgFiles,
}

#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Ignore the ModuleManager cache and parse every .cfg.
    pub force_raw: bool,
    /// Localization language node, e.g. "en-us".
    pub language: String,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            force_raw: false,
            language: "en-us".into(),
        }
    }
}

/// A top-level config node and the GameData-relative file it came from
/// (forward slashes, e.g. `Squad/Parts/Command/foo/foo.cfg`).
#[derive(Debug, Clone)]
pub struct ConfigEntry {
    pub url: String,
    pub node: ConfigNode,
}

#[derive(Debug, Clone)]
pub struct FileWarning {
    pub file: String,
    pub warning: ParseWarning,
}

#[derive(Debug, Clone)]
pub struct LoadStats {
    pub source: Source,
    pub files_read: usize,
    pub bytes_read: u64,
    pub elapsed: Duration,
    pub warnings: Vec<FileWarning>,
    /// Part names that appeared more than once (each listed once, in load order).
    pub duplicate_parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartInfo {
    /// Name as written in the cfg, e.g. `mk1pod_v2`.
    pub name: String,
    /// Display title with localization resolved.
    pub title: String,
    pub manufacturer: Option<String>,
    pub category: Option<String>,
    /// Dry mass as written in the cfg. KSP uses tonnes; convert at the sim boundary.
    pub mass_t: Option<f64>,
    pub cost: Option<f64>,
    pub tech_required: Option<String>,
    /// GameData-relative cfg the part came from.
    pub source: String,
    /// GameData-relative model paths without extension (from MODEL nodes or `mesh`).
    pub models: Vec<String>,
    pub modules: Vec<String>,
}

impl PartInfo {
    fn from_node(url: &str, node: &ConfigNode, loc: &HashMap<String, String>) -> Self {
        let name = node.value("name").unwrap_or_default().to_string();
        let title = resolve(node.value("title").unwrap_or(&name), loc);

        let mut models: Vec<String> = node
            .nodes_named("MODEL")
            .filter_map(|m| m.value("model"))
            .map(str::to_string)
            .collect();
        if models.is_empty()
            && let Some(mesh) = node.value("mesh")
        {
            let dir = url.rsplit_once('/').map_or("", |(d, _)| d);
            let stem = mesh.rsplit_once('.').map_or(mesh, |(s, _)| s);
            models.push(if dir.is_empty() {
                stem.to_string()
            } else {
                format!("{dir}/{stem}")
            });
        }

        Self {
            title,
            manufacturer: node.value("manufacturer").map(|m| resolve(m, loc)),
            category: node.value("category").map(str::to_string),
            mass_t: node.value("mass").and_then(|v| v.parse().ok()),
            cost: node.value("cost").and_then(|v| v.parse().ok()),
            tech_required: node.value("TechRequired").map(str::to_string),
            source: url.to_string(),
            models,
            modules: node
                .nodes_named("MODULE")
                .filter_map(|m| m.value("name"))
                .map(str::to_string)
                .collect(),
            name,
        }
    }

    /// KSP treats `_` and `.` in part names as the same (craft files use dots).
    pub fn matches_name(&self, name: &str) -> bool {
        self.name.len() == name.len()
            && self
                .name
                .bytes()
                .zip(name.bytes())
                .all(|(a, b)| a == b || (matches!(a, b'_' | b'.') && matches!(b, b'_' | b'.')))
    }
}

fn resolve(s: &str, loc: &HashMap<String, String>) -> String {
    if s.starts_with('#') {
        loc.get(s).cloned().unwrap_or_else(|| s.to_string())
    } else {
        s.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct Catalog {
    pub gamedata: PathBuf,
    pub parts: Vec<PartInfo>,
    pub localization: HashMap<String, String>,
    pub stats: LoadStats,
}

impl Catalog {
    /// Case-insensitive substring search over part name and title.
    pub fn search(&self, query: &str) -> Vec<&PartInfo> {
        let q = query.to_lowercase();
        self.parts
            .iter()
            .filter(|p| p.name.to_lowercase().contains(&q) || p.title.to_lowercase().contains(&q))
            .collect()
    }

    pub fn part(&self, name: &str) -> Option<&PartInfo> {
        self.parts.iter().find(|p| p.matches_name(name))
    }

    /// Every part name that was defined more than once, with each definition
    /// in load order. Names come in the order of `stats.duplicate_parts`.
    /// Names are compared exactly, the same way duplicates are counted at load.
    pub fn duplicates(&self) -> Vec<(&str, Vec<&PartInfo>)> {
        let mut by_name: HashMap<&str, Vec<&PartInfo>> = HashMap::new();
        for p in &self.parts {
            by_name.entry(p.name.as_str()).or_default().push(p);
        }
        self.stats
            .duplicate_parts
            .iter()
            .map(|name| {
                let defs = by_name.remove(name.as_str()).unwrap_or_default();
                (name.as_str(), defs)
            })
            .collect()
    }
}

/// Load configs and build the part catalog.
pub fn load(ksp_path: &Path, opts: &LoadOptions) -> Result<Catalog, LoadError> {
    let start = Instant::now();
    let gamedata = locate_gamedata(ksp_path)?;
    let cache = gamedata.join(MM_CACHE_FILE);

    let raw = if !opts.force_raw && cache.is_file() {
        load_mm_cache(&cache)?
    } else {
        load_raw(&gamedata)?
    };

    let localization = build_localization(&raw.entries, &opts.language);

    let mut seen = HashSet::new();
    let mut dup_set = HashSet::new();
    let mut duplicate_parts = Vec::new();
    let parts: Vec<PartInfo> = raw
        .entries
        .iter()
        .filter(|e| e.node.name == "PART")
        .map(|e| PartInfo::from_node(&e.url, &e.node, &localization))
        .inspect(|p| {
            if !seen.insert(p.name.clone()) && dup_set.insert(p.name.clone()) {
                duplicate_parts.push(p.name.clone());
            }
        })
        .collect();

    Ok(Catalog {
        gamedata,
        parts,
        localization,
        stats: LoadStats {
            source: raw.source,
            files_read: raw.files_read,
            bytes_read: raw.bytes_read,
            elapsed: start.elapsed(),
            warnings: raw.warnings,
            duplicate_parts,
        },
    })
}

struct RawLoad {
    source: Source,
    entries: Vec<ConfigEntry>,
    files_read: usize,
    bytes_read: u64,
    warnings: Vec<FileWarning>,
}

fn read_text(path: &Path) -> Result<(String, u64), LoadError> {
    let bytes = std::fs::read(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let len = bytes.len() as u64;
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    Ok((text, len))
}

fn rel_url(gamedata: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(gamedata).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn load_raw(gamedata: &Path) -> Result<RawLoad, LoadError> {
    let mut paths: Vec<PathBuf> = walkdir::WalkDir::new(gamedata)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(walkdir::DirEntry::into_path)
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cfg"))
        })
        .collect();
    paths.sort();

    let parsed = paths
        .par_iter()
        .map(|path| {
            let (text, len) = read_text(path)?;
            Ok((rel_url(gamedata, path), len, ksp_cfg::parse(&text)))
        })
        .collect::<Result<Vec<_>, LoadError>>()?;

    let mut out = RawLoad {
        source: Source::RawCfgFiles,
        entries: Vec::new(),
        files_read: parsed.len(),
        bytes_read: 0,
        warnings: Vec::new(),
    };
    for (url, len, p) in parsed {
        out.bytes_read += len;
        out.warnings
            .extend(p.warnings.into_iter().map(|warning| FileWarning {
                file: url.clone(),
                warning,
            }));
        out.entries
            .extend(p.root.nodes.into_iter().map(|node| ConfigEntry {
                url: url.clone(),
                node,
            }));
    }
    Ok(out)
}

/// The cache wraps each config as `UrlConfig { parentUrl = <file>  <NODE> { ... } }`.
/// Anything not wrapped that way is kept as-is with the cache file as its url.
fn load_mm_cache(path: &Path) -> Result<RawLoad, LoadError> {
    let (text, len) = read_text(path)?;
    let parsed = ksp_cfg::parse(&text);

    let mut entries = Vec::new();
    for node in parsed.root.nodes {
        if node.name == "UrlConfig" {
            let url = node
                .value("parentUrl")
                .unwrap_or(MM_CACHE_FILE)
                .trim_start_matches('/')
                .to_string();
            entries.extend(node.nodes.into_iter().map(|n| ConfigEntry {
                url: url.clone(),
                node: n,
            }));
        } else {
            entries.push(ConfigEntry {
                url: MM_CACHE_FILE.into(),
                node,
            });
        }
    }

    Ok(RawLoad {
        source: Source::ModuleManagerCache,
        entries,
        files_read: 1,
        bytes_read: len,
        warnings: parsed
            .warnings
            .into_iter()
            .map(|warning| FileWarning {
                file: MM_CACHE_FILE.into(),
                warning,
            })
            .collect(),
    })
}

/// `Localization { en-us { #key = text } }`. Later files override earlier ones.
fn build_localization(entries: &[ConfigEntry], language: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for e in entries.iter().filter(|e| e.node.name == "Localization") {
        for lang in e
            .node
            .nodes
            .iter()
            .filter(|n| n.name.eq_ignore_ascii_case(language))
        {
            for (k, v) in &lang.values {
                map.insert(k.clone(), v.clone());
            }
        }
    }
    map
}
