use sha2::{Digest, Sha256};
use std::path::PathBuf;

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
        assert_eq!(
            metadata["controls"]["version"]["result"]["data"]["version"],
            std::env::var("CARGO_PKG_VERSION").expect("build version")
        );
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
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
