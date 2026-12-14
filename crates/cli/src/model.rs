//! `kerbal model`: parse a part's `.mu` file(s) and print what's inside.
//! `kerbal models`: parse every `.mu` under GameData and report failures.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use gamedata::{Catalog, PartInfo};
use mu::{ColliderShape, Component, Model, Node, Shader};

/// Result of parsing every `.mu` file under a GameData folder.
#[derive(Debug, Default)]
pub struct SweepReport {
    pub files: usize,
    pub bytes: u64,
    /// Time spent in `mu::parse` only (file reads excluded).
    pub parse_time: Duration,
    /// Format version (from the header, `None` if unreadable) -> (ok, failed).
    pub by_version: BTreeMap<Option<i32>, (usize, usize)>,
    /// GameData-relative path and error, in path order.
    pub failures: Vec<(String, String)>,
    /// Transforms with a `Node::legacy_extra` value (v0-2 files).
    pub legacy_extra: usize,
    /// Of those, how many differ from the transform's `scale[0]` (expected 0).
    pub legacy_extra_mismatch: usize,
}

/// Parse every `.mu` under `gamedata`, in sorted path order.
pub fn sweep(gamedata: &Path) -> SweepReport {
    let mut report = SweepReport::default();
    let files = walkdir::WalkDir::new(gamedata)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("mu"))
        });
    for entry in files {
        let rel = entry
            .path()
            .strip_prefix(gamedata)
            .unwrap_or(entry.path())
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        report.files += 1;
        let data = match std::fs::read(entry.path()) {
            Ok(d) => d,
            Err(e) => {
                report.by_version.entry(None).or_default().1 += 1;
                report.failures.push((rel, e.to_string()));
                continue;
            }
        };
        report.bytes += data.len() as u64;
        let version = data
            .get(4..8)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let start = Instant::now();
        let parsed = mu::parse(&data);
        report.parse_time += start.elapsed();
        let counts = report.by_version.entry(version).or_default();
        match parsed {
            Ok(model) => {
                counts.0 += 1;
                for n in &model.nodes {
                    if let Some(v) = n.legacy_extra {
                        report.legacy_extra += 1;
                        if v.to_bits() != n.scale[0].to_bits() {
                            report.legacy_extra_mismatch += 1;
                        }
                    }
                }
            }
            Err(e) => {
                counts.1 += 1;
                report.failures.push((rel, e.to_string()));
            }
        }
    }
    report
}

impl fmt::Display for SweepReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (path, err) in &self.failures {
            writeln!(f, "{path}: {err}")?;
        }
        if !self.failures.is_empty() {
            writeln!(f)?;
        }
        writeln!(f, "version     ok  failed")?;
        for (v, (ok, failed)) in &self.by_version {
            let v = v.map_or_else(|| "?".to_string(), |v| v.to_string());
            writeln!(f, "{v:>7} {ok:>6} {failed:>7}")?;
        }
        if self.legacy_extra > 0 {
            writeln!(
                f,
                "v0-2 transform extra f32: {} transform(s), {} differ from scale.x",
                self.legacy_extra, self.legacy_extra_mismatch
            )?;
        }
        let failed = self.failures.len();
        writeln!(
            f,
            "{} file(s), {:.1} MB: {} ok, {failed} failed, parse time {} ms",
            self.files,
            self.bytes as f64 / 1_048_576.0,
            self.files - failed,
            self.parse_time.as_millis()
        )
    }
}

/// Print every model a part uses.
pub fn print_part(cat: &Catalog, p: &PartInfo) -> ExitCode {
    let models = model_paths(cat, p);
    if models.is_empty() {
        eprintln!(
            "{} has no MODEL, no `mesh` and no .mu file in its folder",
            p.name
        );
        return ExitCode::FAILURE;
    }
    println!("{}  ({})", p.title, p.name);
    let mut code = ExitCode::SUCCESS;
    for rel in &models {
        println!();
        let path = gamedata_path(&cat.gamedata, rel);
        if print_file(&path, rel) != ExitCode::SUCCESS {
            code = ExitCode::FAILURE;
        }
    }
    code
}

/// GameData-relative `.mu` paths for a part. Falls back to the first `.mu` in
/// the part's folder when the cfg names none.
/// TODO(verify): that fallback is what the game does for cfgs with no MODEL/mesh.
fn model_paths(cat: &Catalog, p: &PartInfo) -> Vec<String> {
    if !p.models.is_empty() {
        return p.models.iter().map(|m| format!("{m}.mu")).collect();
    }
    let dir = p.source.rsplit_once('/').map_or("", |(d, _)| d);
    let Ok(entries) = std::fs::read_dir(gamedata_path(&cat.gamedata, dir)) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.to_ascii_lowercase().ends_with(".mu"))
        .collect();
    found.sort();
    found
        .into_iter()
        .take(1)
        .map(|n| {
            if dir.is_empty() {
                n
            } else {
                format!("{dir}/{n}")
            }
        })
        .collect()
}

fn gamedata_path(gamedata: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(gamedata.to_path_buf(), |p, c| p.join(c))
}

/// Parse one file and print its summary. `label` is how the file is named in output.
pub fn print_file(path: &Path, label: &str) -> ExitCode {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{label}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let start = Instant::now();
    let parsed = mu::parse(&data);
    let elapsed = start.elapsed();
    match parsed {
        Ok(model) => {
            print!(
                "{}",
                describe(&model, label, data.len(), elapsed.as_secs_f64())
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{label}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn describe(m: &Model, label: &str, bytes: usize, secs: f64) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{label}  (v{}, \"{}\", {:.1} KB, parsed in {:.2} ms)",
        m.version,
        m.name,
        bytes as f64 / 1024.0,
        secs * 1000.0
    );
    tree(&mut s, m, 0, 1);

    if !m.materials.is_empty() {
        s.push_str("materials:\n");
        for (i, mat) in m.materials.iter().enumerate() {
            let shader = match &mat.shader {
                Shader::Named(n) => n.clone(),
                Shader::Legacy(l) => format!("legacy {l:?}"),
            };
            let _ = write!(s, "  [{i}] {}  {shader}", mat.name);
            for (slot, t) in mat.textures() {
                let tex = usize::try_from(t.index)
                    .ok()
                    .and_then(|i| m.textures.get(i))
                    .map_or("?", |t| t.name.as_str());
                let _ = write!(s, "  {slot}={tex}");
            }
            s.push('\n');
        }
    }
    if !m.textures.is_empty() {
        s.push_str("textures:\n");
        for (i, t) in m.textures.iter().enumerate() {
            let kind = if t.kind == 1 { "normal map" } else { "texture" };
            let _ = writeln!(s, "  [{i}] {}  ({kind})", t.name);
        }
    }

    let (mut verts, mut tris, mut meshes) = (0, 0, 0);
    for (_, mesh) in m.meshes() {
        meshes += 1;
        verts += mesh.vertex_count;
        tris += mesh.triangle_count();
    }
    let _ = writeln!(
        s,
        "total: {} node(s), {meshes} mesh(es), {verts} vertices, {tris} triangles",
        m.nodes.len()
    );
    s
}

fn tree(s: &mut String, m: &Model, idx: usize, depth: usize) {
    let n = &m.nodes[idx];
    let _ = writeln!(s, "{}{}{}", "  ".repeat(depth), n.name, components(n));
    for &c in &n.children {
        tree(s, m, c, depth + 1);
    }
}

fn components(n: &Node) -> String {
    let parts: Vec<String> = n
        .components
        .iter()
        .map(|c| match c {
            Component::MeshFilter(mesh) => format!(
                "mesh {}v/{}t{}",
                mesh.vertex_count,
                mesh.triangle_count(),
                submeshes(mesh.submeshes.len())
            ),
            Component::MeshRenderer(r) => format!("renderer {:?}", r.materials),
            Component::SkinnedMeshRenderer(r) => format!(
                "skinned {}v/{}t, {} bone(s), materials {:?}",
                r.mesh.vertex_count,
                r.mesh.triangle_count(),
                r.bones.len(),
                r.materials
            ),
            Component::Collider(c) => {
                let shape = match &c.shape {
                    ColliderShape::Mesh { convex, mesh } => format!(
                        "{}mesh collider {}v/{}t",
                        if *convex { "convex " } else { "" },
                        mesh.vertex_count,
                        mesh.triangle_count()
                    ),
                    ColliderShape::Sphere { .. } => "sphere collider".into(),
                    ColliderShape::Capsule { .. } => "capsule collider".into(),
                    ColliderShape::Box { .. } => "box collider".into(),
                    ColliderShape::Wheel(_) => "wheel collider".into(),
                };
                if c.is_trigger {
                    format!("{shape} (trigger)")
                } else {
                    shape
                }
            }
            Component::Animation(a) => {
                let names: Vec<_> = a.clips.iter().map(|c| c.name.as_str()).collect();
                format!("animation {names:?}")
            }
            Component::Light(_) => "light".into(),
            Component::Camera(_) => "camera".into(),
            Component::Particles(_) => "particles".into(),
        })
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("  · {}", parts.join(" · "))
    }
}

fn submeshes(n: usize) -> String {
    if n > 1 {
        format!(", {n} submeshes")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Root with one child mesh, built by hand (no KSP files).
    fn sample() -> Vec<u8> {
        let mut b = Vec::new();
        let i = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        let f = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        let st = |b: &mut Vec<u8>, s: &str| {
            b.push(s.len() as u8);
            b.extend_from_slice(s.as_bytes());
        };
        let xf = |b: &mut Vec<u8>, name: &str| {
            st(b, name);
            for v in [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
                f(b, v);
            }
        };
        i(&mut b, mu::MAGIC);
        i(&mut b, 5);
        st(&mut b, "demo");
        xf(&mut b, "root");
        i(&mut b, mu::token::CHILD_TRANSFORM_START);
        xf(&mut b, "hull");
        i(&mut b, mu::token::MESH_FILTER);
        for v in [
            mu::token::MESH_START,
            3,
            1,
            mu::token::MESH_TRIANGLES,
            3,
            0,
            1,
            2,
        ] {
            i(&mut b, v);
        }
        i(&mut b, mu::token::MESH_END);
        i(&mut b, mu::token::BOX_COLLIDER);
        for _ in 0..6 {
            f(&mut b, 1.0);
        }
        i(&mut b, mu::token::CHILD_TRANSFORM_END);
        i(&mut b, mu::token::TEXTURES);
        i(&mut b, 1);
        st(&mut b, "hull_d");
        i(&mut b, 0);
        b
    }

    #[test]
    fn describes_tree_and_totals() {
        let m = mu::parse(&sample()).unwrap();
        let out = describe(&m, "Test/demo.mu", 2048, 0.0005);
        assert!(out.starts_with("Test/demo.mu  (v5, \"demo\", 2.0 KB, parsed in 0.50 ms)\n"));
        assert!(out.contains("\n  root\n    hull  · mesh 3v/1t · box collider\n"));
        assert!(out.contains("  [0] hull_d  (texture)\n"));
        assert!(out.ends_with("total: 2 node(s), 1 mesh(es), 3 vertices, 1 triangles\n"));
    }

    #[test]
    fn sweep_counts_versions_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let gd = dir.path();
        let good = sample();
        std::fs::create_dir_all(gd.join("A").join("Sub")).unwrap();
        std::fs::write(gd.join("A").join("good.mu"), &good).unwrap();
        // Uppercase extension still counts; cut short so it fails.
        std::fs::write(gd.join("A").join("Sub").join("bad.MU"), &good[..40]).unwrap();
        std::fs::write(gd.join("A").join("notes.txt"), b"not a model").unwrap();

        let r = sweep(gd);
        assert_eq!(r.files, 2);
        assert_eq!(r.by_version.get(&Some(5)), Some(&(1, 1)));
        assert_eq!(r.failures.len(), 1);
        assert_eq!(r.failures[0].0, "A/Sub/bad.MU");
        assert!(r.failures[0].1.contains("unexpected end of file"));
        assert_eq!(r.legacy_extra, 0);

        let out = r.to_string();
        assert!(out.starts_with("A/Sub/bad.MU: at byte "));
        assert!(out.contains("\n      5      1       1\n"));
        assert!(out.contains("2 file(s)"));
        assert!(out.contains("1 ok, 1 failed"));
    }

    #[test]
    fn gamedata_paths_use_platform_separators() {
        let p = gamedata_path(Path::new("GD"), "Squad/Parts/x/model.mu");
        assert_eq!(
            p,
            Path::new("GD")
                .join("Squad")
                .join("Parts")
                .join("x")
                .join("model.mu")
        );
    }
}
