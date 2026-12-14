//! Reader for KSP's binary `.mu` model format.
//!
//! The layout follows the community notes in the io_kspblender project
//! (`mu.py` in taniwha/io_object_mu). Nothing here comes from KSP's own code.
//!
//! The file is a flat stream of little-endian tokens with no block lengths, so
//! every entry type has to be read in full just to find the next one. This
//! reader is strict: an unknown token, a short read or an out-of-range index is
//! an error with the byte offset where it happened, never a panic and never a
//! silent skip that would misread the rest of the file.
//!
//! Data is kept exactly as stored, in Unity's coordinates (left-handed, Y up).
//! Vectors are `[x, y, z]`, rotations are quaternions `[x, y, z, w]`, and
//! triangle indices keep their stored winding. Converting axes or winding is the
//! renderer's job.

use std::fmt;

/// `MODEL_BINARY` magic number at the start of every `.mu` file.
pub const MAGIC: i32 = 76543;
/// Newest file version the reader understands.
pub const MAX_VERSION: i32 = 5;
/// Files older than this version store one extra f32 per transform
/// (see [`Node::legacy_extra`]).
pub const LEGACY_TRANSFORM_BELOW: i32 = 3;

/// Entry tokens. Values from the io_kspblender notes.
pub mod token {
    pub const CHILD_TRANSFORM_START: i32 = 0;
    pub const CHILD_TRANSFORM_END: i32 = 1;
    pub const ANIMATION: i32 = 2;
    pub const MESH_COLLIDER: i32 = 3;
    pub const SPHERE_COLLIDER: i32 = 4;
    pub const CAPSULE_COLLIDER: i32 = 5;
    pub const BOX_COLLIDER: i32 = 6;
    pub const MESH_FILTER: i32 = 7;
    pub const MESH_RENDERER: i32 = 8;
    pub const SKINNED_MESH_RENDERER: i32 = 9;
    pub const MATERIALS: i32 = 10;
    pub const MATERIAL: i32 = 11;
    pub const TEXTURES: i32 = 12;
    pub const MESH_START: i32 = 13;
    pub const MESH_VERTS: i32 = 14;
    pub const MESH_UV: i32 = 15;
    pub const MESH_UV2: i32 = 16;
    pub const MESH_NORMALS: i32 = 17;
    pub const MESH_TANGENTS: i32 = 18;
    pub const MESH_TRIANGLES: i32 = 19;
    pub const MESH_BONE_WEIGHTS: i32 = 20;
    pub const MESH_BIND_POSES: i32 = 21;
    pub const MESH_END: i32 = 22;
    pub const LIGHT: i32 = 23;
    pub const TAG_AND_LAYER: i32 = 24;
    pub const MESH_COLLIDER2: i32 = 25;
    pub const SPHERE_COLLIDER2: i32 = 26;
    pub const CAPSULE_COLLIDER2: i32 = 27;
    pub const BOX_COLLIDER2: i32 = 28;
    pub const WHEEL_COLLIDER: i32 = 29;
    pub const CAMERA: i32 = 30;
    pub const PARTICLES: i32 = 31;
    pub const MESH_VERTEX_COLORS: i32 = 32;
}

// ---------------------------------------------------------------------------
// Data model
// ---------------------------------------------------------------------------

/// A parsed `.mu` file.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub version: i32,
    /// Name stored in the header.
    pub name: String,
    /// Transform tree. `nodes[0]` is the root; children come after their parent.
    pub nodes: Vec<Node>,
    /// Materials in file order. `MeshRenderer::materials` indexes into this.
    pub materials: Vec<Material>,
    /// Textures in file order. `TextureRef::index` indexes into this.
    pub textures: Vec<Texture>,
}

impl Model {
    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    /// Every mesh in the model (render meshes and collider meshes), in node order.
    pub fn meshes(&self) -> impl Iterator<Item = (&Node, &Mesh)> {
        self.nodes.iter().flat_map(|n| {
            n.components
                .iter()
                .filter_map(move |c| c.mesh().map(|m| (n, m)))
        })
    }
}

/// One transform in the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub position: [f32; 3],
    /// Quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    /// Extra f32 stored after the scale in file versions 0-2 (`None` for v3+).
    /// Not in the io_kspblender notes. Found by sweeping a real stock install:
    /// all 101 v0-2 files have it, no v3+ file does, and in all 683 transforms
    /// it equals `scale[0]` bit for bit, so it looks like a redundant copy.
    /// Kept as read; nothing uses it. TODO(verify): its original meaning.
    pub legacy_extra: Option<f32>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Unity tag and layer, if the file has them.
    pub tag: Option<String>,
    pub layer: Option<i32>,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    MeshFilter(Mesh),
    MeshRenderer(MeshRenderer),
    SkinnedMeshRenderer(SkinnedMeshRenderer),
    Collider(Collider),
    Animation(Animation),
    Light(Light),
    Camera(Camera),
    Particles(Particles),
}

impl Component {
    /// The mesh this component carries, if any.
    pub fn mesh(&self) -> Option<&Mesh> {
        match self {
            Component::MeshFilter(m) => Some(m),
            Component::SkinnedMeshRenderer(s) => Some(&s.mesh),
            Component::Collider(Collider {
                shape: ColliderShape::Mesh { mesh, .. },
                ..
            }) => Some(mesh),
            _ => None,
        }
    }
}

/// Vertex data. Every per-vertex array is either empty or has `vertex_count` entries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mesh {
    pub vertex_count: usize,
    /// Submesh count from the mesh header (may differ from `submeshes.len()`).
    pub declared_submeshes: i32,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// `[x, y, z, w]`, `w` is the bitangent sign.
    pub tangents: Vec<[f32; 4]>,
    pub uv: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    /// RGBA bytes.
    pub colors: Vec<[u8; 4]>,
    pub bone_weights: Vec<BoneWeight>,
    /// Row data of 4x4 matrices as stored.
    pub bind_poses: Vec<[f32; 16]>,
    /// One index list per submesh, three indices per triangle, stored winding.
    pub submeshes: Vec<Vec<u32>>,
}

impl Mesh {
    pub fn triangle_count(&self) -> usize {
        self.submeshes.iter().map(|s| s.len() / 3).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneWeight {
    pub bones: [i32; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshRenderer {
    pub cast_shadows: bool,
    pub receive_shadows: bool,
    /// Indices into `Model::materials`, one per submesh.
    pub materials: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinnedMeshRenderer {
    pub materials: Vec<i32>,
    pub bounds_center: [f32; 3],
    pub bounds_size: [f32; 3],
    pub quality: i32,
    pub update_when_offscreen: bool,
    pub bones: Vec<String>,
    pub mesh: Mesh,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Collider {
    /// Only the `*_COLLIDER2` tokens store this; the older ones read as `false`.
    pub is_trigger: bool,
    pub shape: ColliderShape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ColliderShape {
    Mesh {
        convex: bool,
        mesh: Mesh,
    },
    Sphere {
        radius: f32,
        center: [f32; 3],
    },
    Capsule {
        radius: f32,
        height: f32,
        direction: i32,
        center: [f32; 3],
    },
    Box {
        size: [f32; 3],
        center: [f32; 3],
    },
    Wheel(WheelCollider),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WheelCollider {
    pub mass: f32,
    pub radius: f32,
    pub suspension_distance: f32,
    pub center: [f32; 3],
    /// spring, damper, target position
    pub spring: [f32; 3],
    /// extremum slip, extremum value, asymptote slip, asymptote value, stiffness
    pub forward_friction: [f32; 5],
    pub sideways_friction: [f32; 5],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub clips: Vec<AnimationClip>,
    /// Default clip name.
    pub clip: String,
    pub auto_play: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationClip {
    pub name: String,
    pub bounds_center: [f32; 3],
    pub bounds_size: [f32; 3],
    pub wrap_mode: i32,
    pub curves: Vec<AnimationCurve>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationCurve {
    /// Transform path relative to the animated node.
    pub path: String,
    pub property: String,
    /// 0 transform, 1 material, 2 light, 3 audio source.
    pub kind: i32,
    pub pre_wrap: i32,
    pub post_wrap: i32,
    pub keys: Vec<Keyframe>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub time: f32,
    pub value: f32,
    pub tangent_in: f32,
    pub tangent_out: f32,
    pub tangent_mode: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub kind: i32,
    pub intensity: f32,
    pub range: f32,
    pub color: [f32; 4],
    pub culling_mask: u32,
    /// Only in file version 2 and later.
    pub spot_angle: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub clear_flags: i32,
    pub background: [f32; 4],
    pub culling_mask: u32,
    pub orthographic: bool,
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    pub depth: f32,
}

/// Legacy particle emitter. Read in full to stay in sync; only a summary is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Particles {
    pub emit: bool,
    pub shape: i32,
    pub render_mode: i32,
    pub count: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub name: String,
    pub shader: Shader,
    /// Properties in file order.
    pub properties: Vec<(String, MaterialValue)>,
}

impl Material {
    /// Texture slots used by this material, in file order.
    pub fn textures(&self) -> impl Iterator<Item = (&str, &TextureRef)> {
        self.properties.iter().filter_map(|(k, v)| match v {
            MaterialValue::Texture(t) => Some((k.as_str(), t)),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shader {
    /// Shader name stored in the file (version 4 and later).
    Named(String),
    /// Built-in shader index (versions 0-3). See [`LegacyShader`].
    Legacy(LegacyShader),
}

/// Fixed shader layouts of file versions 0-3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyShader {
    Diffuse = 1,
    Specular = 2,
    Bumped = 3,
    BumpedSpecular = 4,
    Emissive = 5,
    EmissiveSpecular = 6,
    EmissiveBumpedSpecular = 7,
    AlphaCutoff = 8,
    AlphaCutoffBumped = 9,
    Alpha = 10,
    AlphaSpecular = 11,
    AlphaUnlit = 12,
    Unlit = 13,
    ParticlesAlphaBlended = 14,
    ParticlesAdditive = 15,
}

impl LegacyShader {
    fn from_i32(v: i32) -> Option<Self> {
        use LegacyShader::*;
        Some(match v {
            1 => Diffuse,
            2 => Specular,
            3 => Bumped,
            4 => BumpedSpecular,
            5 => Emissive,
            6 => EmissiveSpecular,
            7 => EmissiveBumpedSpecular,
            8 => AlphaCutoff,
            9 => AlphaCutoffBumped,
            10 => Alpha,
            11 => AlphaSpecular,
            12 => AlphaUnlit,
            13 => Unlit,
            14 => ParticlesAlphaBlended,
            15 => ParticlesAdditive,
            _ => return None,
        })
    }

    /// The fixed property list this shader stores, in file order.
    fn layout(self) -> &'static [(&'static str, Slot)] {
        use LegacyShader::*;
        use Slot::{Color as C, Float as F, Tex as T};
        match self {
            Diffuse | Alpha => &[("_MainTex", T)],
            Specular => &[("_MainTex", T), ("_SpecColor", C), ("_Shininess", F)],
            Bumped => &[("_MainTex", T), ("_BumpMap", T)],
            BumpedSpecular => &[
                ("_MainTex", T),
                ("_BumpMap", T),
                ("_SpecColor", C),
                ("_Shininess", F),
            ],
            Emissive => &[("_MainTex", T), ("_Emissive", T), ("_EmissiveColor", C)],
            EmissiveSpecular => &[
                ("_MainTex", T),
                ("_SpecColor", C),
                ("_Shininess", F),
                ("_Emissive", T),
                ("_EmissiveColor", C),
            ],
            EmissiveBumpedSpecular => &[
                ("_MainTex", T),
                ("_BumpMap", T),
                ("_SpecColor", C),
                ("_Shininess", F),
                ("_Emissive", T),
                ("_EmissiveColor", C),
            ],
            AlphaCutoff => &[("_MainTex", T), ("_Cutoff", F)],
            AlphaCutoffBumped => &[("_MainTex", T), ("_BumpMap", T), ("_Cutoff", F)],
            AlphaSpecular => &[
                ("_MainTex", T),
                ("_Gloss", F),
                ("_SpecColor", C),
                ("_Shininess", F),
            ],
            AlphaUnlit | Unlit => &[("_MainTex", T), ("_Color", C)],
            ParticlesAlphaBlended | ParticlesAdditive => {
                &[("_MainTex", T), ("_Color", C), ("_InvFade", F)]
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Tex,
    Color,
    Float,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaterialValue {
    Color([f32; 4]),
    Vector([f32; 4]),
    Float(f32),
    /// A float property declared with a range in the shader.
    Range(f32),
    Texture(TextureRef),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureRef {
    /// Index into `Model::textures`.
    pub index: i32,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    /// File name as stored, usually without folder (e.g. `model000.dds` or `model000`).
    pub name: String,
    /// 0 plain texture, 1 normal map.
    pub kind: i32,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct MuError {
    /// Byte offset where the problem was found.
    pub offset: usize,
    pub kind: ErrorKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErrorKind {
    BadMagic(i32),
    UnsupportedVersion(i32),
    UnexpectedEof,
    StringTooLong,
    /// A token that isn't valid at this point in the stream.
    UnexpectedToken {
        token: i32,
        context: &'static str,
    },
    /// A negative count, or one bigger than the bytes left in the file.
    BadCount(i32),
    IndexCountNotMultipleOf3(usize),
    IndexOutOfRange {
        index: i32,
        vertex_count: usize,
    },
    UnknownLegacyShader(i32),
    UnknownPropertyType(i32),
    /// The file ended inside a child transform.
    UnclosedTransform,
    TrailingBytes(usize),
}

impl fmt::Display for MuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at byte {}: ", self.offset)?;
        match &self.kind {
            ErrorKind::BadMagic(m) => write!(f, "not a .mu file (magic {m}, expected {MAGIC})"),
            ErrorKind::UnsupportedVersion(v) => {
                write!(f, "unsupported .mu version {v} (max {MAX_VERSION})")
            }
            ErrorKind::UnexpectedEof => write!(f, "unexpected end of file"),
            ErrorKind::StringTooLong => write!(f, "bad string length"),
            ErrorKind::UnexpectedToken { token, context } => {
                write!(f, "unexpected token {token} in {context}")
            }
            ErrorKind::BadCount(n) => write!(f, "bad element count {n}"),
            ErrorKind::IndexCountNotMultipleOf3(n) => {
                write!(f, "triangle index count {n} is not a multiple of 3")
            }
            ErrorKind::IndexOutOfRange {
                index,
                vertex_count,
            } => write!(
                f,
                "triangle index {index} out of range ({vertex_count} vertices)"
            ),
            ErrorKind::UnknownLegacyShader(s) => write!(f, "unknown legacy shader type {s}"),
            ErrorKind::UnknownPropertyType(t) => write!(f, "unknown material property type {t}"),
            ErrorKind::UnclosedTransform => write!(f, "file ended inside a child transform"),
            ErrorKind::TrailingBytes(n) => write!(f, "{n} unread byte(s) after the model"),
        }
    }
}

impl std::error::Error for MuError {}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

/// Parse a whole `.mu` file.
pub fn parse(data: &[u8]) -> Result<Model, MuError> {
    let mut r = Reader { data, pos: 0 };

    let magic = r.i32()?;
    if magic != MAGIC {
        return Err(r.err_at(0, ErrorKind::BadMagic(magic)));
    }
    let version = r.i32()?;
    if !(0..=MAX_VERSION).contains(&version) {
        return Err(r.err_at(4, ErrorKind::UnsupportedVersion(version)));
    }
    let name = r.string()?;

    let mut model = Model {
        version,
        name,
        nodes: vec![r.transform(version, None)?],
        materials: Vec::new(),
        textures: Vec::new(),
    };

    // Node indices from the root down to the transform being filled.
    let mut stack = vec![0usize];
    while let Some(&current) = stack.last() {
        if r.at_end() {
            // The root has no END token; it runs to the end of the file.
            if stack.len() == 1 {
                break;
            }
            return Err(r.err(ErrorKind::UnclosedTransform));
        }
        let at = r.pos;
        let tok = r.i32()?;
        use token::*;
        let component = match tok {
            CHILD_TRANSFORM_START => {
                let node = r.transform(version, Some(current))?;
                let idx = model.nodes.len();
                model.nodes.push(node);
                model.nodes[current].children.push(idx);
                stack.push(idx);
                continue;
            }
            CHILD_TRANSFORM_END => {
                if stack.len() == 1 {
                    // The writer never closes the root; stop reading the tree here
                    // and let the trailing-bytes check below report anything after.
                    // TODO(verify): no real file seen with a root END yet.
                    break;
                }
                stack.pop();
                continue;
            }
            TAG_AND_LAYER => {
                let tag = r.string()?;
                let layer = r.i32()?;
                let node = &mut model.nodes[current];
                node.tag = Some(tag);
                node.layer = Some(layer);
                continue;
            }
            MATERIALS => {
                let n = r.count(6)?;
                for _ in 0..n {
                    let m = r.material(version)?;
                    model.materials.push(m);
                }
                continue;
            }
            TEXTURES => {
                let n = r.count(5)?;
                for _ in 0..n {
                    let name = r.string()?;
                    let kind = r.i32()?;
                    model.textures.push(Texture { name, kind });
                }
                continue;
            }
            ANIMATION => Component::Animation(r.animation()?),
            MESH_FILTER => Component::MeshFilter(r.mesh()?),
            MESH_RENDERER => {
                let (cast_shadows, receive_shadows) = if version > 0 {
                    (r.bool()?, r.bool()?)
                } else {
                    (true, true)
                };
                Component::MeshRenderer(MeshRenderer {
                    cast_shadows,
                    receive_shadows,
                    materials: r.i32_list()?,
                })
            }
            SKINNED_MESH_RENDERER => {
                let materials = r.i32_list()?;
                let bounds_center = r.v3()?;
                let bounds_size = r.v3()?;
                let quality = r.i32()?;
                let update_when_offscreen = r.bool()?;
                let n = r.count(1)?;
                let mut bones = Vec::with_capacity(n);
                for _ in 0..n {
                    bones.push(r.string()?);
                }
                Component::SkinnedMeshRenderer(SkinnedMeshRenderer {
                    materials,
                    bounds_center,
                    bounds_size,
                    quality,
                    update_when_offscreen,
                    bones,
                    mesh: r.mesh()?,
                })
            }
            MESH_COLLIDER | SPHERE_COLLIDER | CAPSULE_COLLIDER | BOX_COLLIDER | MESH_COLLIDER2
            | SPHERE_COLLIDER2 | CAPSULE_COLLIDER2 | BOX_COLLIDER2 => {
                let is_trigger = if tok >= MESH_COLLIDER2 {
                    r.bool()?
                } else {
                    false
                };
                let shape = match tok {
                    MESH_COLLIDER | MESH_COLLIDER2 => ColliderShape::Mesh {
                        convex: r.bool()?,
                        mesh: r.mesh()?,
                    },
                    SPHERE_COLLIDER | SPHERE_COLLIDER2 => ColliderShape::Sphere {
                        radius: r.f32()?,
                        center: r.v3()?,
                    },
                    CAPSULE_COLLIDER | CAPSULE_COLLIDER2 => ColliderShape::Capsule {
                        radius: r.f32()?,
                        height: r.f32()?,
                        direction: r.i32()?,
                        center: r.v3()?,
                    },
                    _ => ColliderShape::Box {
                        size: r.v3()?,
                        center: r.v3()?,
                    },
                };
                Component::Collider(Collider { is_trigger, shape })
            }
            WHEEL_COLLIDER => Component::Collider(Collider {
                is_trigger: false,
                shape: ColliderShape::Wheel(WheelCollider {
                    mass: r.f32()?,
                    radius: r.f32()?,
                    suspension_distance: r.f32()?,
                    center: r.v3()?,
                    spring: r.floats()?,
                    forward_friction: r.floats()?,
                    sideways_friction: r.floats()?,
                }),
            }),
            LIGHT => Component::Light(Light {
                kind: r.i32()?,
                intensity: r.f32()?,
                range: r.f32()?,
                color: r.floats()?,
                culling_mask: r.u32()?,
                spot_angle: if version > 1 { Some(r.f32()?) } else { None },
            }),
            CAMERA => Component::Camera(Camera {
                clear_flags: r.i32()?,
                background: r.floats()?,
                culling_mask: r.u32()?,
                orthographic: r.bool()?,
                fov: r.f32()?,
                near: r.f32()?,
                far: r.f32()?,
                depth: r.f32()?,
            }),
            PARTICLES => Component::Particles(r.particles()?),
            _ => {
                return Err(r.err_at(
                    at,
                    ErrorKind::UnexpectedToken {
                        token: tok,
                        context: "transform",
                    },
                ));
            }
        };
        model.nodes[current].components.push(component);
    }

    if !r.at_end() {
        let left = r.data.len() - r.pos;
        return Err(r.err(ErrorKind::TrailingBytes(left)));
    }
    Ok(model)
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn err(&self, kind: ErrorKind) -> MuError {
        self.err_at(self.pos, kind)
    }

    fn err_at(&self, offset: usize, kind: ErrorKind) -> MuError {
        MuError { offset, kind }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], MuError> {
        if n > self.remaining() {
            return Err(self.err(ErrorKind::UnexpectedEof));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], MuError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, MuError> {
        Ok(self.bytes(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, MuError> {
        Ok(self.u8()? != 0)
    }

    fn i32(&mut self) -> Result<i32, MuError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, MuError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32, MuError> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], MuError> {
        let mut out = [0f32; N];
        for v in &mut out {
            *v = self.f32()?;
        }
        Ok(out)
    }

    fn v3(&mut self) -> Result<[f32; 3], MuError> {
        self.floats()
    }

    /// A non-negative element count whose elements (at least `min_size` bytes
    /// each) fit in what's left of the file. Guards allocations on bad input.
    fn count(&mut self, min_size: usize) -> Result<usize, MuError> {
        let at = self.pos;
        let n = self.i32()?;
        let Ok(len) = usize::try_from(n) else {
            return Err(self.err_at(at, ErrorKind::BadCount(n)));
        };
        if len.saturating_mul(min_size) > self.remaining() {
            return Err(self.err_at(at, ErrorKind::BadCount(n)));
        }
        Ok(len)
    }

    /// .NET `BinaryWriter` string: 7-bit varint byte length, then the bytes.
    /// TODO(verify): decoded as UTF-8 (lossy). io_kspblender reads bytes as Latin-1.
    fn string(&mut self) -> Result<String, MuError> {
        let at = self.pos;
        let mut len: usize = 0;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            len |= usize::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                let bytes = self.bytes(len)?;
                return Ok(String::from_utf8_lossy(bytes).into_owned());
            }
        }
        Err(self.err_at(at, ErrorKind::StringTooLong))
    }

    fn i32_list(&mut self) -> Result<Vec<i32>, MuError> {
        let n = self.count(4)?;
        (0..n).map(|_| self.i32()).collect()
    }

    fn transform(&mut self, version: i32, parent: Option<usize>) -> Result<Node, MuError> {
        Ok(Node {
            name: self.string()?,
            position: self.v3()?,
            rotation: self.floats()?,
            scale: self.v3()?,
            legacy_extra: if version < LEGACY_TRANSFORM_BELOW {
                Some(self.f32()?)
            } else {
                None
            },
            parent,
            children: Vec::new(),
            tag: None,
            layer: None,
            components: Vec::new(),
        })
    }

    fn mesh(&mut self) -> Result<Mesh, MuError> {
        use token::*;
        let at = self.pos;
        let start = self.i32()?;
        if start != MESH_START {
            return Err(self.err_at(
                at,
                ErrorKind::UnexpectedToken {
                    token: start,
                    context: "mesh start",
                },
            ));
        }
        // Vertex count is only checked against the file size once an array uses it.
        let vc_at = self.pos;
        let vc = self.i32()?;
        let Ok(vertex_count) = usize::try_from(vc) else {
            return Err(self.err_at(vc_at, ErrorKind::BadCount(vc)));
        };
        let mut mesh = Mesh {
            vertex_count,
            declared_submeshes: self.i32()?,
            ..Mesh::default()
        };

        loop {
            let at = self.pos;
            let tok = self.i32()?;
            match tok {
                MESH_END => break,
                MESH_VERTS => mesh.positions = self.per_vertex(vertex_count, 12, Self::v3)?,
                MESH_NORMALS => mesh.normals = self.per_vertex(vertex_count, 12, Self::v3)?,
                MESH_TANGENTS => {
                    mesh.tangents = self.per_vertex(vertex_count, 16, Self::floats)?;
                }
                MESH_UV => mesh.uv = self.per_vertex(vertex_count, 8, Self::floats)?,
                MESH_UV2 => mesh.uv2 = self.per_vertex(vertex_count, 8, Self::floats)?,
                MESH_VERTEX_COLORS => {
                    mesh.colors = self.per_vertex(vertex_count, 4, Self::array)?;
                }
                MESH_BONE_WEIGHTS => {
                    mesh.bone_weights = self.per_vertex(vertex_count, 32, |r| {
                        let mut w = BoneWeight {
                            bones: [0; 4],
                            weights: [0.0; 4],
                        };
                        for i in 0..4 {
                            w.bones[i] = r.i32()?;
                            w.weights[i] = r.f32()?;
                        }
                        Ok(w)
                    })?;
                }
                MESH_BIND_POSES => {
                    let n = self.count(64)?;
                    mesh.bind_poses = (0..n).map(|_| self.floats()).collect::<Result<_, _>>()?;
                }
                MESH_TRIANGLES => {
                    let n_at = self.pos;
                    let n = self.count(4)?;
                    if n % 3 != 0 {
                        return Err(self.err_at(n_at, ErrorKind::IndexCountNotMultipleOf3(n)));
                    }
                    let mut idx = Vec::with_capacity(n);
                    for _ in 0..n {
                        let i_at = self.pos;
                        let i = self.i32()?;
                        match u32::try_from(i) {
                            Ok(u) if (u as usize) < vertex_count => idx.push(u),
                            _ => {
                                return Err(self.err_at(
                                    i_at,
                                    ErrorKind::IndexOutOfRange {
                                        index: i,
                                        vertex_count,
                                    },
                                ));
                            }
                        }
                    }
                    mesh.submeshes.push(idx);
                }
                _ => {
                    return Err(self.err_at(
                        at,
                        ErrorKind::UnexpectedToken {
                            token: tok,
                            context: "mesh",
                        },
                    ));
                }
            }
        }
        Ok(mesh)
    }

    fn per_vertex<T>(
        &mut self,
        n: usize,
        size: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, MuError>,
    ) -> Result<Vec<T>, MuError> {
        if n.saturating_mul(size) > self.remaining() {
            return Err(self.err(ErrorKind::UnexpectedEof));
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(read(self)?);
        }
        Ok(out)
    }

    fn texture_ref(&mut self) -> Result<TextureRef, MuError> {
        Ok(TextureRef {
            index: self.i32()?,
            scale: self.floats()?,
            offset: self.floats()?,
        })
    }

    fn material(&mut self, version: i32) -> Result<Material, MuError> {
        let name = self.string()?;
        let mut properties = Vec::new();
        let shader = if version >= 4 {
            let shader = self.string()?;
            let n = self.count(6)?;
            for _ in 0..n {
                let key = self.string()?;
                let t_at = self.pos;
                let kind = self.i32()?;
                let value = match kind {
                    0 => MaterialValue::Color(self.floats()?),
                    1 => MaterialValue::Vector(self.floats()?),
                    2 => MaterialValue::Float(self.f32()?),
                    3 => MaterialValue::Range(self.f32()?),
                    4 => MaterialValue::Texture(self.texture_ref()?),
                    _ => return Err(self.err_at(t_at, ErrorKind::UnknownPropertyType(kind))),
                };
                properties.push((key, value));
            }
            Shader::Named(shader)
        } else {
            let s_at = self.pos;
            let s = self.i32()?;
            let Some(legacy) = LegacyShader::from_i32(s) else {
                return Err(self.err_at(s_at, ErrorKind::UnknownLegacyShader(s)));
            };
            for &(key, slot) in legacy.layout() {
                let value = match slot {
                    Slot::Tex => MaterialValue::Texture(self.texture_ref()?),
                    Slot::Color => MaterialValue::Color(self.floats()?),
                    Slot::Float => MaterialValue::Float(self.f32()?),
                };
                properties.push((key.to_string(), value));
            }
            Shader::Legacy(legacy)
        };
        Ok(Material {
            name,
            shader,
            properties,
        })
    }

    fn animation(&mut self) -> Result<Animation, MuError> {
        let n = self.count(1)?;
        let mut clips = Vec::with_capacity(n);
        for _ in 0..n {
            let name = self.string()?;
            let bounds_center = self.v3()?;
            let bounds_size = self.v3()?;
            let wrap_mode = self.i32()?;
            let nc = self.count(1)?;
            let mut curves = Vec::with_capacity(nc);
            for _ in 0..nc {
                let path = self.string()?;
                let property = self.string()?;
                let mut kind = self.i32()?;
                let a = self.i32()?;
                let b = self.i32()?;
                let (pre_wrap, post_wrap, keys_at, key_count) = if kind == 8 {
                    // Known bad exporter output (per io_kspblender): the type slot
                    // holds 8, and the wrap pair is really (wrap, key count).
                    // TODO(verify): which wrap value belongs where in this case.
                    kind = i32::from(path.starts_with("material"));
                    (a, a, self.pos - 4, b)
                } else {
                    let at = self.pos;
                    (a, b, at, self.i32()?)
                };
                let Ok(key_count) = usize::try_from(key_count) else {
                    return Err(self.err_at(keys_at, ErrorKind::BadCount(key_count)));
                };
                let keys = self.per_vertex(key_count, 20, |r| {
                    Ok(Keyframe {
                        time: r.f32()?,
                        value: r.f32()?,
                        tangent_in: r.f32()?,
                        tangent_out: r.f32()?,
                        tangent_mode: r.i32()?,
                    })
                })?;
                curves.push(AnimationCurve {
                    path,
                    property,
                    kind,
                    pre_wrap,
                    post_wrap,
                    keys,
                });
            }
            clips.push(AnimationClip {
                name,
                bounds_center,
                bounds_size,
                wrap_mode,
                curves,
            });
        }
        Ok(Animation {
            clips,
            clip: self.string()?,
            auto_play: self.bool()?,
        })
    }

    fn particles(&mut self) -> Result<Particles, MuError> {
        let emit = self.bool()?;
        let shape = self.i32()?;
        // shape3d, shape2d, shape1d, color
        self.bytes(12 + 8 + 4 + 16)?;
        // useWorldSpace
        self.bytes(1)?;
        // size, energy, emission (min/max each)
        self.bytes(8 + 8 + 8)?;
        // world, local, random velocity; emitter velocity scale, angular, random angular
        self.bytes(36 + 12)?;
        // rndRotation, doesAnimateColor
        self.bytes(2)?;
        // colorAnimation (5 colors), world and local rotation axis, sizeGrow
        self.bytes(80 + 24 + 4)?;
        // rndForce, force, damping
        self.bytes(24 + 4)?;
        // castShadows, receiveShadows
        self.bytes(2)?;
        // lengthScale, velocityScale, maxParticleSize
        self.bytes(12)?;
        let render_mode = self.i32()?;
        // uvAnimation x tile, y tile, cycles
        self.bytes(12)?;
        let count = self.i32()?;
        Ok(Particles {
            emit,
            shape,
            render_mode,
            count,
        })
    }
}
