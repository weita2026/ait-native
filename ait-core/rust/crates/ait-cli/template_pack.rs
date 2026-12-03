//! Build-only packer; readable .md.in inputs are not linked into the executable.
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub const LEVEL: i32 = 3;
pub const MANIFEST: &str = "resources/team_templates/manifest.json";

pub struct Packed {
    pub compressed: Vec<u8>,
    pub raw_len: usize,
    pub raw_sha256: [u8; 32],
    pub document_bytes: usize,
    pub seed_bytes: usize,
    pub inputs: Vec<PathBuf>,
}

pub fn build(root: &Path) -> Result<Packed, String> {
    let manifest = root.join(MANIFEST);
    let mut paths: Vec<String> =
        serde_json::from_slice(&std::fs::read(&manifest).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    paths.sort();
    if paths.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("Duplicate template input path".into());
    }
    let mut inputs = vec![manifest];
    let mut files = Vec::new();
    let mut document_bytes = 0;
    for path in paths {
        if path.contains('\\')
            || path.contains(':')
            || !path.ends_with(".md")
            || !Path::new(&path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(format!("Invalid template input path: {path}"));
        }
        let input = root
            .join("resources/team_templates")
            .join(format!("{path}.in"));
        let body = std::fs::read_to_string(&input).map_err(|error| error.to_string())?;
        document_bytes += body.len();
        inputs.push(input);
        files.push(serde_json::json!({"path": path, "body": body}));
    }
    let seed = ait_core::agent_binary_db::single_team::pristine::generate()
        .map_err(|error| error.to_string())?;
    let seed_bytes = seed.agents().len() + seed.payload().len();
    let raw = serde_json::to_vec(&serde_json::json!({"version": 1, "files": files,
        "seeds": {"agents.bin": seed.agents(), "agents_payload.bin": seed.payload()}}))
    .map_err(|error| error.to_string())?;
    let mut encoder =
        zstd::stream::Encoder::new(Vec::new(), LEVEL).map_err(|error| error.to_string())?;
    encoder
        .include_checksum(true)
        .map_err(|error| error.to_string())?;
    encoder.write_all(&raw).map_err(|error| error.to_string())?;
    let compressed = encoder.finish().map_err(|error| error.to_string())?;
    Ok(Packed {
        compressed,
        raw_len: raw.len(),
        raw_sha256: Sha256::digest(&raw).into(),
        document_bytes,
        seed_bytes,
        inputs,
    })
}
