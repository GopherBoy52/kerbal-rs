//! Loader tests against a hand-written fake GameData tree (no KSP files).

use std::fs;
use std::path::Path;

use gamedata::{LoadOptions, Source, load, locate_gamedata};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// KSP-root/GameData with two parts, a localization file and one broken file.
fn fake_install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let gd = dir.path().join("GameData");

    write(
        &gd,
        "TestMod/Parts/Tank/tank.cfg",
        "PART\n{\n name = test_tank\n title = #loc_tank\n manufacturer = Acme\n \
         category = FuelTank\n mass = 0.25\n cost = 150\n TechRequired = basicRocketry\n \
         mesh = model.mu\n MODULE { name = ModuleFuelTank }\n}\n",
    );
    write(
        &gd,
        "TestMod/Parts/Pod/pod.cfg",
        "PART\n{\n name = test.pod\n title = Test Pod\n MODEL\n {\n  model = TestMod/Shared/pod\n }\n \
         MODULE { name = ModuleCommand }\n MODULE { name = ModuleSAS }\n}\n",
    );
    write(
        &gd,
        "TestMod/Localization/en-us.cfg",
        "Localization\n{\n en-us\n {\n  #loc_tank = Test Fuel Tank\n }\n fr-fr\n {\n  #loc_tank = Réservoir\n }\n}\n",
    );
    write(
        &gd,
        "Broken/bad.cfg",
        "PART\n{\n name = broken_part\n}\n}\n",
    );
    write(&gd, "TestMod/readme.txt", "PART { name = not_a_cfg }");
    dir
}

#[test]
fn locate_accepts_root_or_gamedata() {
    let dir = fake_install();
    let gd = dir.path().join("GameData");
    assert_eq!(locate_gamedata(dir.path()).unwrap(), gd);
    assert_eq!(locate_gamedata(&gd).unwrap(), gd);
    assert!(locate_gamedata(&dir.path().join("nope")).is_err());
}

#[test]
fn raw_scan_builds_catalog() {
    let dir = fake_install();
    let cat = load(dir.path(), &LoadOptions::default()).unwrap();

    assert_eq!(cat.stats.source, Source::RawCfgFiles);
    assert_eq!(cat.stats.files_read, 4, "txt files are ignored");
    assert_eq!(cat.parts.len(), 3);

    let tank = cat.part("test_tank").unwrap();
    assert_eq!(tank.title, "Test Fuel Tank");
    assert_eq!(tank.manufacturer.as_deref(), Some("Acme"));
    assert_eq!(tank.category.as_deref(), Some("FuelTank"));
    assert_eq!(tank.mass_t, Some(0.25));
    assert_eq!(tank.cost, Some(150.0));
    assert_eq!(tank.tech_required.as_deref(), Some("basicRocketry"));
    assert_eq!(tank.source, "TestMod/Parts/Tank/tank.cfg");
    assert_eq!(tank.models, ["TestMod/Parts/Tank/model"]);
    assert_eq!(tank.modules, ["ModuleFuelTank"]);

    let pod = cat.part("test.pod").unwrap();
    assert_eq!(pod.models, ["TestMod/Shared/pod"]);
    assert_eq!(pod.modules, ["ModuleCommand", "ModuleSAS"]);

    // The stray '}' in Broken/bad.cfg is reported, not fatal.
    assert_eq!(cat.stats.warnings.len(), 1);
    assert_eq!(cat.stats.warnings[0].file, "Broken/bad.cfg");
}

#[test]
fn underscore_and_dot_names_match() {
    let dir = fake_install();
    let cat = load(dir.path(), &LoadOptions::default()).unwrap();
    assert!(cat.part("test.tank").is_some());
    assert!(cat.part("test_pod").is_some());
    assert!(cat.part("test-pod").is_none());
}

#[test]
fn other_language() {
    let dir = fake_install();
    let opts = LoadOptions {
        language: "fr-fr".into(),
        ..LoadOptions::default()
    };
    let cat = load(dir.path(), &opts).unwrap();
    assert_eq!(cat.part("test_tank").unwrap().title, "Réservoir");
}

#[test]
fn search_is_case_insensitive_over_name_and_title() {
    let dir = fake_install();
    let cat = load(dir.path(), &LoadOptions::default()).unwrap();
    let hits: Vec<_> = cat.search("FUEL").iter().map(|p| p.name.as_str()).collect();
    assert_eq!(hits, ["test_tank"]);
    assert_eq!(cat.search("test").len(), 2);
}

#[test]
fn load_order_is_deterministic() {
    let dir = fake_install();
    let a = load(dir.path(), &LoadOptions::default()).unwrap();
    let b = load(dir.path(), &LoadOptions::default()).unwrap();
    assert_eq!(a.parts, b.parts);
}

#[test]
fn mm_cache_is_preferred_and_can_be_skipped() {
    let dir = fake_install();
    write(
        &dir.path().join("GameData"),
        "ModuleManager.ConfigCache",
        "UrlConfig\n{\n parentUrl = /Patched/Parts/Big/big.cfg\n PART\n {\n  name = patched_part\n  mass = 2\n  mesh = big.mu\n }\n}\n\
         UrlConfig\n{\n parentUrl = /Patched/Parts/Big/big.cfg\n PART\n {\n  name = patched_part\n }\n}\n",
    );

    let cat = load(dir.path(), &LoadOptions::default()).unwrap();
    assert_eq!(cat.stats.source, Source::ModuleManagerCache);
    assert_eq!(cat.stats.files_read, 1);
    let p = cat.part("patched_part").unwrap();
    assert_eq!(p.source, "Patched/Parts/Big/big.cfg");
    assert_eq!(p.models, ["Patched/Parts/Big/big"]);
    assert_eq!(cat.stats.duplicate_parts, ["patched_part"]);

    let raw = load(
        dir.path(),
        &LoadOptions {
            force_raw: true,
            ..LoadOptions::default()
        },
    )
    .unwrap();
    assert_eq!(raw.stats.source, Source::RawCfgFiles);
    assert!(raw.part("patched_part").is_none());
}

#[test]
fn duplicates_list_every_definition_in_load_order() {
    let dir = fake_install();
    write(
        &dir.path().join("GameData"),
        "OtherMod/tank_copy.cfg",
        "PART\n{\n name = test_tank\n title = Copied Tank\n}\n",
    );
    let cat = load(dir.path(), &LoadOptions::default()).unwrap();
    assert_eq!(cat.stats.duplicate_parts, ["test_tank"]);

    let dups = cat.duplicates();
    assert_eq!(dups.len(), 1);
    let (name, defs) = &dups[0];
    assert_eq!(*name, "test_tank");
    let sources: Vec<_> = defs.iter().map(|p| p.source.as_str()).collect();
    assert_eq!(
        sources,
        ["OtherMod/tank_copy.cfg", "TestMod/Parts/Tank/tank.cfg"],
        "raw scan reads files in sorted path order"
    );
}

/// Runs against your real install: set KSP_ROOT and run
/// `cargo test -p gamedata --release -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_install_loads() {
    let Ok(root) = std::env::var("KSP_ROOT") else {
        eprintln!("KSP_ROOT not set; skipping");
        return;
    };
    for force_raw in [false, true] {
        let cat = load(
            Path::new(&root),
            &LoadOptions {
                force_raw,
                ..LoadOptions::default()
            },
        )
        .unwrap();
        eprintln!(
            "{:?}: {} parts, {} files, {} warnings, {:?}",
            cat.stats.source,
            cat.parts.len(),
            cat.stats.files_read,
            cat.stats.warnings.len(),
            cat.stats.elapsed
        );
        assert!(cat.parts.len() > 100, "stock KSP has a few hundred parts");
        let untranslated = cat
            .parts
            .iter()
            .filter(|p| p.title.starts_with('#'))
            .count();
        assert_eq!(untranslated, 0, "every stock title should resolve");
    }
}
