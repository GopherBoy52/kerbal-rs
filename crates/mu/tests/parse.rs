//! `.mu` reader tests. Every fixture is built byte by byte here from the format
//! notes; no KSP files are used.

use mu::token::*;
use mu::*;

/// Little-endian writer for hand-built `.mu` fixtures. The second field is the
/// file version, which decides the transform layout.
#[derive(Default)]
struct W(Vec<u8>, i32);

impl W {
    fn header(version: i32, name: &str) -> Self {
        let mut w = W(Vec::new(), version);
        w.i32(MAGIC).i32(version).str(name);
        w
    }
    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn fs(&mut self, vs: &[f32]) -> &mut Self {
        for &v in vs {
            self.f32(v);
        }
        self
    }
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn str(&mut self, s: &str) -> &mut Self {
        let mut n = s.len();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                self.0.push(b);
                break;
            }
            self.0.push(b | 0x80);
        }
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn transform(&mut self, name: &str, pos: [f32; 3]) -> &mut Self {
        self.scaled_transform(name, pos, [1.0, 1.0, 1.0])
    }
    /// Versions 0-2 store scale.x a second time after the scale, as seen in
    /// every old file on a real install.
    fn scaled_transform(&mut self, name: &str, pos: [f32; 3], scale: [f32; 3]) -> &mut Self {
        self.str(name).fs(&pos).fs(&[0.0, 0.0, 0.0, 1.0]).fs(&scale);
        if self.1 < LEGACY_TRANSFORM_BELOW {
            self.f32(scale[0]);
        }
        self
    }
    /// A one-triangle mesh with positions, normals and UVs.
    fn triangle_mesh(&mut self) -> &mut Self {
        self.i32(MESH_START).i32(3).i32(1);
        self.i32(MESH_VERTS)
            .fs(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        self.i32(MESH_NORMALS)
            .fs(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        self.i32(MESH_UV).fs(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        self.i32(MESH_TRIANGLES).i32(3).i32(0).i32(1).i32(2);
        self.i32(MESH_END)
    }
    fn texref(&mut self, index: i32) -> &mut Self {
        self.i32(index).fs(&[1.0, 1.0, 0.0, 0.0])
    }
}

fn ok(w: &W) -> Model {
    match parse(&w.0) {
        Ok(m) => m,
        Err(e) => panic!("parse failed: {e}"),
    }
}

fn err(w: &W) -> MuError {
    parse(&w.0).expect_err("expected an error")
}

#[test]
fn minimal_root_only() {
    let mut w = W::header(5, "empty");
    w.transform("root", [1.0, 2.0, 3.0]);
    let m = ok(&w);
    assert_eq!(m.version, 5);
    assert_eq!(m.name, "empty");
    assert_eq!(m.nodes.len(), 1);
    let r = m.root();
    assert_eq!(r.name, "root");
    assert_eq!(r.position, [1.0, 2.0, 3.0]);
    assert_eq!(r.rotation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(r.scale, [1.0, 1.0, 1.0]);
    assert_eq!(r.parent, None);
    assert!(r.components.is_empty());
}

#[test]
fn old_versions_have_extra_transform_float() {
    for version in 0..LEGACY_TRANSFORM_BELOW {
        let mut w = W::header(version, "old");
        w.scaled_transform("root", [0.0; 3], [2.5, 2.5, 0.25]);
        w.i32(CHILD_TRANSFORM_START)
            .scaled_transform("child", [1.0, 0.0, 0.0], [0.75, 1.0, 1.0]);
        w.i32(TAG_AND_LAYER).str("t").i32(3);
        w.i32(CHILD_TRANSFORM_END);
        let m = ok(&w);
        assert_eq!(m.nodes.len(), 2, "v{version}");
        assert_eq!(m.root().scale, [2.5, 2.5, 0.25]);
        assert_eq!(m.root().legacy_extra, Some(2.5));
        assert_eq!(m.nodes[1].legacy_extra, Some(0.75));
        assert_eq!(m.nodes[1].layer, Some(3));
    }

    // From v3 on there is no extra float: one where a token belongs is an error.
    let mut w = W::header(LEGACY_TRANSFORM_BELOW, "new");
    w.transform("root", [0.0; 3]);
    assert_eq!(ok(&w).root().legacy_extra, None);
    let at = w.0.len();
    w.f32(1.0);
    let e = err(&w);
    assert_eq!(e.offset, at);
    assert_eq!(
        e.kind,
        ErrorKind::UnexpectedToken {
            token: 1.0f32.to_bits() as i32,
            context: "transform"
        }
    );
}

#[test]
fn tree_mesh_renderer_materials_textures() {
    let mut w = W::header(5, "tank");
    w.transform("root", [0.0; 3]);
    w.i32(TAG_AND_LAYER).str("Untagged").i32(0);
    w.i32(CHILD_TRANSFORM_START)
        .transform("body", [0.0, 1.0, 0.0]);
    w.i32(MESH_FILTER).triangle_mesh();
    w.i32(MESH_RENDERER).u8(1).u8(0).i32(1).i32(0);
    w.i32(CHILD_TRANSFORM_START)
        .transform("cap", [0.0, 2.0, 0.0]);
    w.i32(CHILD_TRANSFORM_END);
    w.i32(CHILD_TRANSFORM_END);
    w.i32(CHILD_TRANSFORM_START)
        .transform("node_top", [0.0, 3.0, 0.0]);
    w.i32(CHILD_TRANSFORM_END);
    // Materials and textures follow the tree at top level.
    w.i32(MATERIALS).i32(1);
    w.str("hull").str("KSP/Bumped Specular").i32(5);
    w.str("_MainTex").i32(4).texref(0);
    w.str("_BumpMap").i32(4).texref(1);
    w.str("_SpecColor").i32(0).fs(&[0.5, 0.5, 0.5, 1.0]);
    w.str("_Offset").i32(1).fs(&[1.0, 2.0, 3.0, 4.0]);
    w.str("_Shininess").i32(3).f32(0.25);
    w.i32(TEXTURES).i32(2);
    w.str("tank_diffuse.dds").i32(0);
    w.str("tank_normal.dds").i32(1);

    let m = ok(&w);
    let names: Vec<_> = m.nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["root", "body", "cap", "node_top"]);
    assert_eq!(m.nodes[0].children, [1, 3]);
    assert_eq!(m.nodes[1].children, [2]);
    assert_eq!(m.nodes[2].parent, Some(1));
    assert_eq!(m.nodes[3].parent, Some(0));
    assert_eq!(m.nodes[0].tag.as_deref(), Some("Untagged"));
    assert_eq!(m.nodes[0].layer, Some(0));

    let body = &m.nodes[1];
    let Component::MeshFilter(mesh) = &body.components[0] else {
        panic!("expected mesh filter, got {:?}", body.components[0]);
    };
    assert_eq!(mesh.vertex_count, 3);
    assert_eq!(mesh.positions[1], [1.0, 0.0, 0.0]);
    assert_eq!(mesh.normals.len(), 3);
    assert_eq!(mesh.uv[2], [0.0, 1.0]);
    assert!(mesh.tangents.is_empty());
    assert_eq!(mesh.submeshes, vec![vec![0, 1, 2]]);
    assert_eq!(mesh.triangle_count(), 1);

    let Component::MeshRenderer(rend) = &body.components[1] else {
        panic!("expected renderer");
    };
    assert!(rend.cast_shadows);
    assert!(!rend.receive_shadows);
    assert_eq!(rend.materials, [0]);

    assert_eq!(m.materials.len(), 1);
    let mat = &m.materials[0];
    assert_eq!(mat.name, "hull");
    assert_eq!(mat.shader, Shader::Named("KSP/Bumped Specular".into()));
    assert_eq!(mat.properties.len(), 5);
    assert_eq!(
        mat.properties[4],
        ("_Shininess".into(), MaterialValue::Range(0.25))
    );
    assert_eq!(
        mat.properties[3],
        (
            "_Offset".into(),
            MaterialValue::Vector([1.0, 2.0, 3.0, 4.0])
        )
    );
    let slots: Vec<_> = mat.textures().map(|(k, t)| (k, t.index)).collect();
    assert_eq!(slots, [("_MainTex", 0), ("_BumpMap", 1)]);

    assert_eq!(m.textures.len(), 2);
    assert_eq!(m.textures[1].name, "tank_normal.dds");
    assert_eq!(m.textures[1].kind, 1);
    assert_eq!(m.meshes().count(), 1);
}

#[test]
fn legacy_material_layouts() {
    let mut w = W::header(3, "old");
    w.transform("root", [0.0; 3]);
    w.i32(MATERIALS).i32(2);
    // BumpedSpecular: tex, tex, color, float
    w.str("a").i32(4);
    w.texref(0).texref(1).fs(&[1.0, 1.0, 1.0, 1.0]).f32(0.5);
    // AlphaSpecular: tex, float, color, float
    w.str("b").i32(11);
    w.texref(0).f32(0.1).fs(&[0.0, 0.0, 0.0, 1.0]).f32(0.2);
    let m = ok(&w);
    assert_eq!(
        m.materials[0].shader,
        Shader::Legacy(LegacyShader::BumpedSpecular)
    );
    let keys: Vec<_> = m.materials[0]
        .properties
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys, ["_MainTex", "_BumpMap", "_SpecColor", "_Shininess"]);
    assert_eq!(
        m.materials[1].shader,
        Shader::Legacy(LegacyShader::AlphaSpecular)
    );
    assert_eq!(
        m.materials[1].properties[3],
        ("_Shininess".into(), MaterialValue::Float(0.2))
    );
}

#[test]
fn version_0_renderer_has_no_shadow_bytes() {
    let mut w = W::header(0, "v0");
    w.transform("root", [0.0; 3]);
    w.i32(MESH_RENDERER).i32(2).i32(0).i32(1);
    let m = ok(&w);
    let Component::MeshRenderer(r) = &m.root().components[0] else {
        panic!()
    };
    assert!(r.cast_shadows && r.receive_shadows);
    assert_eq!(r.materials, [0, 1]);
}

#[test]
fn colliders_light_camera() {
    let mut w = W::header(2, "misc");
    w.transform("root", [0.0; 3]);
    w.i32(BOX_COLLIDER)
        .fs(&[1.0, 2.0, 3.0])
        .fs(&[0.0, 0.5, 0.0]);
    w.i32(SPHERE_COLLIDER2).u8(1).f32(0.75).fs(&[0.0; 3]);
    w.i32(CAPSULE_COLLIDER)
        .f32(0.5)
        .f32(2.0)
        .i32(1)
        .fs(&[0.0; 3]);
    w.i32(MESH_COLLIDER2).u8(0).u8(1).triangle_mesh();
    w.i32(WHEEL_COLLIDER)
        .f32(0.1)
        .f32(0.3)
        .f32(0.2)
        .fs(&[0.0; 3]);
    w.fs(&[1.0, 2.0, 3.0]).fs(&[0.0; 5]).fs(&[9.0; 5]);
    w.i32(LIGHT)
        .i32(1)
        .f32(2.0)
        .f32(10.0)
        .fs(&[1.0; 4])
        .u32(0xffff_ffff)
        .f32(45.0);
    w.i32(CAMERA).i32(2).fs(&[0.0; 4]).u32(1).u8(0);
    w.f32(60.0).f32(0.1).f32(100.0).f32(0.0);

    let m = ok(&w);
    let c = &m.root().components;
    assert_eq!(c.len(), 7);
    assert_eq!(
        c[0],
        Component::Collider(Collider {
            is_trigger: false,
            shape: ColliderShape::Box {
                size: [1.0, 2.0, 3.0],
                center: [0.0, 0.5, 0.0]
            }
        })
    );
    assert!(matches!(
        &c[1],
        Component::Collider(Collider { is_trigger: true, shape: ColliderShape::Sphere { radius, .. } }) if *radius == 0.75
    ));
    assert!(matches!(
        &c[2],
        Component::Collider(Collider {
            shape: ColliderShape::Capsule { direction: 1, .. },
            ..
        })
    ));
    assert!(matches!(
        &c[3],
        Component::Collider(Collider {
            is_trigger: false,
            shape: ColliderShape::Mesh { convex: true, .. }
        })
    ));
    let Component::Collider(Collider {
        shape: ColliderShape::Wheel(wh),
        ..
    }) = &c[4]
    else {
        panic!()
    };
    assert_eq!(wh.spring, [1.0, 2.0, 3.0]);
    assert_eq!(wh.sideways_friction, [9.0; 5]);
    let Component::Light(l) = &c[5] else { panic!() };
    assert_eq!(l.spot_angle, Some(45.0));
    assert_eq!(l.culling_mask, u32::MAX);
    let Component::Camera(cam) = &c[6] else {
        panic!()
    };
    assert_eq!(cam.fov, 60.0);
    assert_eq!(cam.far, 100.0);
    // Collider meshes are listed too.
    assert_eq!(m.meshes().count(), 1);
}

#[test]
fn version_1_light_has_no_spot_angle() {
    let mut w = W::header(1, "l");
    w.transform("root", [0.0; 3]);
    w.i32(LIGHT).i32(0).f32(1.0).f32(5.0).fs(&[1.0; 4]).u32(1);
    let m = ok(&w);
    let Component::Light(l) = &m.root().components[0] else {
        panic!()
    };
    assert_eq!(l.spot_angle, None);
}

#[test]
fn animation_clips_and_keys() {
    let mut w = W::header(5, "anim");
    w.transform("root", [0.0; 3]);
    w.i32(ANIMATION).i32(1);
    w.str("deploy").fs(&[0.0; 3]).fs(&[1.0; 3]).i32(2).i32(2);
    // Normal curve: type, pre, post, key count, keys.
    w.str("arm")
        .str("m_LocalPosition.x")
        .i32(0)
        .i32(1)
        .i32(2)
        .i32(2);
    w.fs(&[0.0, 0.0, 0.0, 0.0]).i32(0);
    w.fs(&[1.0, 5.0, 0.0, 0.0]).i32(0);
    // Bad-exporter curve: type 8, then (wrap, key count).
    w.str("material/x").str("_Color.r").i32(8).i32(4).i32(1);
    w.fs(&[0.5, 1.0, 0.0, 0.0]).i32(3);
    w.str("deploy").u8(1);

    let m = ok(&w);
    let Component::Animation(a) = &m.root().components[0] else {
        panic!()
    };
    assert_eq!(a.clip, "deploy");
    assert!(a.auto_play);
    let clip = &a.clips[0];
    assert_eq!(clip.wrap_mode, 2);
    assert_eq!(clip.curves.len(), 2);
    let c0 = &clip.curves[0];
    assert_eq!((c0.kind, c0.pre_wrap, c0.post_wrap), (0, 1, 2));
    assert_eq!(c0.keys[1].value, 5.0);
    let c1 = &clip.curves[1];
    assert_eq!(c1.kind, 1, "material path guesses material curve");
    assert_eq!(c1.pre_wrap, 4);
    assert_eq!(c1.keys.len(), 1);
    assert_eq!(c1.keys[0].tangent_mode, 3);
}

#[test]
fn particles_are_read_in_full() {
    let mut w = W::header(5, "fx");
    w.transform("root", [0.0; 3]);
    w.i32(PARTICLES).u8(1).i32(2);
    // Everything between `shape` and `particleRenderMode`, per the notes:
    // 40 + 1 + 24 + 48 + 2 + 108 + 28 + 2 + 12 = 265 bytes.
    w.0.extend(std::iter::repeat_n(0u8, 265));
    w.i32(3); // render mode
    w.i32(1).i32(1).i32(0); // uv animation
    w.i32(50); // count
    w.i32(TAG_AND_LAYER).str("t").i32(7); // proves we stayed in sync
    let m = ok(&w);
    assert_eq!(
        m.root().components[0],
        Component::Particles(Particles {
            emit: true,
            shape: 2,
            render_mode: 3,
            count: 50
        })
    );
    assert_eq!(m.root().layer, Some(7));
}

#[test]
fn skinned_mesh_with_bones() {
    let mut w = W::header(5, "skin");
    w.transform("root", [0.0; 3]);
    w.i32(SKINNED_MESH_RENDERER).i32(1).i32(0);
    w.fs(&[0.0; 3]).fs(&[1.0; 3]).i32(4).u8(1);
    w.i32(2).str("hip").str("knee");
    w.i32(MESH_START).i32(1).i32(1);
    w.i32(MESH_VERTS).fs(&[0.0; 3]);
    w.i32(MESH_TANGENTS).fs(&[1.0, 0.0, 0.0, -1.0]);
    w.i32(MESH_VERTEX_COLORS).u8(255).u8(0).u8(0).u8(128);
    w.i32(MESH_UV2).fs(&[0.5, 0.5]);
    w.i32(MESH_BONE_WEIGHTS);
    w.i32(0)
        .f32(0.75)
        .i32(1)
        .f32(0.25)
        .i32(0)
        .f32(0.0)
        .i32(0)
        .f32(0.0);
    w.i32(MESH_BIND_POSES).i32(1).fs(&[0.0; 16]);
    w.i32(MESH_END);
    let m = ok(&w);
    let Component::SkinnedMeshRenderer(s) = &m.root().components[0] else {
        panic!()
    };
    assert_eq!(s.bones, ["hip", "knee"]);
    assert_eq!(s.quality, 4);
    assert_eq!(s.mesh.tangents[0][3], -1.0);
    assert_eq!(s.mesh.colors[0], [255, 0, 0, 128]);
    assert_eq!(s.mesh.uv2[0], [0.5, 0.5]);
    assert_eq!(s.mesh.bone_weights[0].bones, [0, 1, 0, 0]);
    assert_eq!(s.mesh.bone_weights[0].weights[1], 0.25);
    assert_eq!(s.mesh.bind_poses.len(), 1);
    assert!(s.mesh.submeshes.is_empty());
}

#[test]
fn long_strings_use_multibyte_length() {
    let long = "x".repeat(300);
    let mut w = W::header(5, &long);
    w.transform("root", [0.0; 3]);
    assert_eq!(w.0[8..10], [0xac, 0x02]); // 300 = 0b10_0101100
    assert_eq!(ok(&w).name, long);
}

#[test]
fn rejects_bad_header() {
    let mut w = W::default();
    w.i32(12345).i32(5);
    assert_eq!(err(&w).kind, ErrorKind::BadMagic(12345));
    let mut w = W::default();
    w.i32(MAGIC).i32(6);
    let e = err(&w);
    assert_eq!(e.kind, ErrorKind::UnsupportedVersion(6));
    assert_eq!(e.offset, 4);
    assert_eq!(err(&W::default()).kind, ErrorKind::UnexpectedEof);
}

#[test]
fn rejects_unknown_tokens_with_offset() {
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    let at = w.0.len();
    w.i32(MATERIAL);
    let e = err(&w);
    assert_eq!(e.offset, at);
    assert_eq!(
        e.kind,
        ErrorKind::UnexpectedToken {
            token: MATERIAL,
            context: "transform"
        }
    );
    assert!(e.to_string().contains(&format!("at byte {at}")));

    // A mesh sub-token outside a mesh is also an error.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]).i32(MESH_VERTS);
    assert!(matches!(
        err(&w).kind,
        ErrorKind::UnexpectedToken {
            token: MESH_VERTS,
            ..
        }
    ));
}

#[test]
fn rejects_bad_meshes() {
    // Index past the vertex count.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    w.i32(MESH_FILTER).i32(MESH_START).i32(2).i32(1);
    w.i32(MESH_TRIANGLES)
        .i32(3)
        .i32(0)
        .i32(1)
        .i32(2)
        .i32(MESH_END);
    assert_eq!(
        err(&w).kind,
        ErrorKind::IndexOutOfRange {
            index: 2,
            vertex_count: 2
        }
    );

    // Index count not a multiple of 3.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    w.i32(MESH_FILTER).i32(MESH_START).i32(3).i32(1);
    w.i32(MESH_TRIANGLES).i32(2).i32(0).i32(1).i32(MESH_END);
    assert_eq!(err(&w).kind, ErrorKind::IndexCountNotMultipleOf3(2));

    // Missing MESH_START.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3])
        .i32(MESH_FILTER)
        .i32(MESH_VERTS);
    assert!(matches!(
        err(&w).kind,
        ErrorKind::UnexpectedToken {
            context: "mesh start",
            ..
        }
    ));

    // Huge vertex count with no data: error, no giant allocation.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    w.i32(MESH_FILTER)
        .i32(MESH_START)
        .i32(i32::MAX)
        .i32(1)
        .i32(MESH_VERTS);
    assert_eq!(err(&w).kind, ErrorKind::UnexpectedEof);
}

#[test]
fn rejects_bad_counts() {
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]).i32(TEXTURES).i32(-1);
    assert_eq!(err(&w).kind, ErrorKind::BadCount(-1));
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]).i32(TEXTURES).i32(1_000_000);
    assert_eq!(err(&w).kind, ErrorKind::BadCount(1_000_000));
}

#[test]
fn rejects_unknown_material_property_and_shader() {
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    w.i32(MATERIALS)
        .i32(1)
        .str("m")
        .str("s")
        .i32(1)
        .str("_X")
        .i32(9);
    assert_eq!(err(&w).kind, ErrorKind::UnknownPropertyType(9));

    let mut w = W::header(3, "x");
    w.transform("root", [0.0; 3]);
    w.i32(MATERIALS).i32(1).str("m").i32(0);
    assert_eq!(err(&w).kind, ErrorKind::UnknownLegacyShader(0));
}

#[test]
fn unclosed_child_and_root_end() {
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]);
    w.i32(CHILD_TRANSFORM_START).transform("child", [0.0; 3]);
    assert_eq!(err(&w).kind, ErrorKind::UnclosedTransform);

    // An END for the root closes the tree; anything after it is reported.
    let mut w = W::header(5, "x");
    w.transform("root", [0.0; 3]).i32(CHILD_TRANSFORM_END);
    assert_eq!(ok(&w).nodes.len(), 1);
    w.u8(0);
    assert_eq!(err(&w).kind, ErrorKind::TrailingBytes(1));
}

#[test]
fn never_panics_on_truncation() {
    let mut w = W::header(5, "tank");
    w.transform("root", [0.0; 3]);
    w.i32(CHILD_TRANSFORM_START).transform("body", [0.0; 3]);
    w.i32(MESH_FILTER).triangle_mesh();
    w.i32(MESH_RENDERER).u8(1).u8(1).i32(1).i32(0);
    w.i32(ANIMATION)
        .i32(1)
        .str("a")
        .fs(&[0.0; 6])
        .i32(0)
        .i32(0)
        .str("a")
        .u8(0);
    w.i32(CHILD_TRANSFORM_END);
    w.i32(MATERIALS)
        .i32(1)
        .str("m")
        .str("s")
        .i32(1)
        .str("_MainTex")
        .i32(4)
        .texref(0);
    w.i32(TEXTURES).i32(1).str("t").i32(0);
    let full = w.0.clone();
    assert!(parse(&full).is_ok());
    // Cutting the file anywhere must give an error (or, at a token boundary
    // inside the root, a shorter valid model), never a panic.
    for len in 0..full.len() {
        let _ = parse(&full[..len]);
    }
    // Flipping any single byte must not panic either.
    for i in 0..full.len() {
        let mut bad = full.clone();
        bad[i] ^= 0xff;
        let _ = parse(&bad);
    }
}
