use sha2::{Digest, Sha256};
use std::path::PathBuf;
mod template_pack;

fn main() {
    const ASSET: &str = "tests/fixtures/language_cli_inventory.json";
    const PARSER: &str = "src/main_app/cli_args.rs";
    println!("cargo:rerun-if-changed={ASSET}");
    println!("cargo:rerun-if-changed={PARSER}");
    println!("cargo:rerun-if-env-changed=AIT_UPDATE_CLI_METADATA");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("crate root"));
    let asset = std::fs::read(root.join(ASSET)).expect("generated CLI metadata source asset");
    let metadata: serde_json::Value =
        serde_json::from_slice(&asset).expect("valid generated CLI metadata JSON");
    assert_eq!(metadata["schema"], "ait.language-cli-inventory/v1");
    let parser = std::fs::read(root.join(PARSER)).expect("native parser source");
    // The existing fixture producer needs to compile once to refresh a grammar
    // change. A normal build always checks the source pin before staging assets.
    if std::env::var_os("AIT_UPDATE_CLI_METADATA").as_deref() != Some(std::ffi::OsStr::new("1")) {
        assert_eq!(metadata["result_contract"], "ait-cli-result/v2");
        assert_eq!(metadata["source_sha256"],format!("{:x}",Sha256::digest(&parser)),"Regenerate the parser metadata with its existing focused producer test before building this candidate.");
        let control_version = &metadata["controls"]["version"]["result"]["data"]["version"];
        let pkg_version = std::env::var("CARGO_PKG_VERSION").expect("build version");
        assert!(
            control_version == "$CARGO_PKG_VERSION" || control_version == pkg_version.as_str(),
            "unexpected CLI metadata control version: {control_version}"
        );
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    let templates = template_pack::build(&root).expect("build current template resource");
    println!("cargo:rerun-if-changed=template_pack.rs");
    for input in &templates.inputs {
        println!("cargo:rerun-if-changed={}", input.display());
    }
    let template_path = out.join("team_templates.zst");
    if std::fs::read(&template_path).ok().as_deref() != Some(&templates.compressed) {
        std::fs::write(&template_path, &templates.compressed).expect("stage compressed templates");
    }
    let template_metadata = format!(
        "const RAW_LEN: usize = {};\nconst RAW_SHA256: [u8; 32] = {:?};\nconst PACK_SHA256: [u8; 32] = {:?};\n#[cfg(test)] const DOCUMENT_BYTES: usize = {};\n#[cfg(test)] const SEED_BYTES: usize = {};\n#[cfg(test)] const COMPRESSION_LEVEL: i32 = {};\n",
        templates.raw_len, templates.raw_sha256, <[u8; 32]>::from(Sha256::digest(&templates.compressed)), templates.document_bytes, templates.seed_bytes, template_pack::LEVEL
    );
    let metadata_path = out.join("team_templates_metadata.rs");
    if std::fs::read_to_string(&metadata_path).ok().as_deref() != Some(&template_metadata) {
        std::fs::write(metadata_path, template_metadata).expect("stage template metadata");
    }
    let profile = out
        .ancestors()
        .nth(3)
        .expect("Cargo profile output directory");
    let destination = profile.join("ait-cli-metadata.json");
    // Cargo may produce this before linking. It is staging input only until the
    // build succeeds and the selected executable passes embedded-byte equality.
    if std::fs::read(&destination).ok().as_deref() != Some(asset.as_slice()) {
        std::fs::write(&destination, &asset).expect("stage same-build CLI metadata");
    }
    println!("cargo:rerun-if-changed={}", destination.display());
}
