//! One lazy, fully validated resource for every current default and pristine pool.
use ait_core::agent_binary_db::single_team::pristine::PristinePoolSeed;
use ait_core::json_support::JsonCodec;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Component, Path},
    sync::OnceLock,
};

include!(concat!(env!("OUT_DIR"), "/team_templates_metadata.rs"));
const PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/team_templates.zst"));
const MAX_RAW_LEN: usize = 4 * 1024 * 1024;
pub(crate) type Pairs<'a> = Vec<(&'a str, &'a str)>;

#[derive(Clone, Copy)]
struct Integrity {
    raw_len: usize,
    raw_sha: [u8; 32],
    pack_sha: [u8; 32],
}
pub(crate) struct Resource<'a> {
    bytes: &'a [u8],
    integrity: Integrity,
    decoded: OnceLock<Result<Templates, String>>,
}
pub(crate) static RESOURCE: Resource<'static> = Resource {
    bytes: PACKED,
    integrity: Integrity {
        raw_len: RAW_LEN,
        raw_sha: RAW_SHA256,
        pack_sha: PACK_SHA256,
    },
    decoded: OnceLock::new(),
};

impl Resource<'_> {
    pub(crate) fn get(&self) -> Result<&Templates, String> {
        self.decoded
            .get_or_init(|| decode(self.bytes, self.integrity))
            .as_ref()
            .map_err(Clone::clone)
    }
}
pub(crate) fn templates() -> Result<&'static Templates, String> {
    RESOURCE.get()
}

#[cfg(test)]
pub(crate) fn all_documents() -> Result<Pairs<'static>, String> {
    Ok(templates()?
        .files
        .iter()
        .map(|doc| (doc.path.as_str(), doc.body.as_str()))
        .collect())
}

#[cfg(test)]
pub(crate) fn damaged_for_test() -> Resource<'static> {
    Resource {
        bytes: &PACKED[..PACKED.len() - 1],
        integrity: RESOURCE.integrity,
        decoded: OnceLock::new(),
    }
}

#[cfg(test)]
pub(crate) fn test_resource<'a>(bytes: &'a [u8], raw: &[u8]) -> Resource<'a> {
    Resource {
        bytes,
        integrity: Integrity {
            raw_len: raw.len(),
            raw_sha: Sha256::digest(raw).into(),
            pack_sha: Sha256::digest(bytes).into(),
        },
        decoded: OnceLock::new(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    path: String,
    body: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedMembers {
    #[serde(rename = "agents.bin")]
    agents: Vec<u8>,
    #[serde(rename = "agents_payload.bin")]
    payload: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    files: Vec<Document>,
    seeds: SeedMembers,
}

pub(crate) struct Templates {
    files: Vec<Document>,
    role_positions: [usize; 82],
    pub(crate) pool: PristinePoolSeed,
}
pub(crate) enum Group {
    Industry,
    Catalog,
    Reference,
}
impl Templates {
    pub(crate) fn role(&self, index: u32) -> (&str, &str) {
        let file = &self.files[self.role_positions[index as usize]];
        (file.path.strip_prefix("roles/").unwrap(), &file.body)
    }
    pub(crate) fn specialists(&self) -> Pairs<'_> {
        (4..82).map(|index| self.role(index)).collect()
    }
    pub(crate) fn pairs(&self, group: Group) -> Pairs<'_> {
        let prefix = match group {
            Group::Industry => "industries/",
            Group::Catalog => "company_roles/",
            Group::Reference => "rust/",
        };
        self.files
            .iter()
            .filter_map(|file| {
                file.path.strip_prefix(prefix).map(|name| {
                    (
                        if matches!(group, Group::Reference) {
                            file.path.as_str()
                        } else {
                            name
                        },
                        file.body.as_str(),
                    )
                })
            })
            .collect()
    }
}

fn decode(bytes: &[u8], expected: Integrity) -> Result<Templates, String> {
    if expected.raw_len > MAX_RAW_LEN
        || <[u8; 32]>::from(Sha256::digest(bytes)) != expected.pack_sha
    {
        return Err("Invalid packaged team resource checksum or size".into());
    }
    let raw = zstd::bulk::decompress(bytes, expected.raw_len)
        .map_err(|error| format!("Cannot decode packaged team resource: {error}"))?;
    if raw.len() != expected.raw_len || <[u8; 32]>::from(Sha256::digest(&raw)) != expected.raw_sha {
        return Err("Invalid decoded team resource checksum or size".into());
    }
    let text = std::str::from_utf8(&raw).map_err(|_| "Team resource is not UTF-8")?;
    let envelope: Envelope =
        JsonCodec::parse_deserializable_with_error_prefix(text, "Invalid team resource")
            .map_err(|error| error.to_string())?;
    validate(envelope)
}

fn validate(envelope: Envelope) -> Result<Templates, String> {
    if envelope.version != 1 || envelope.files.len() != 96 {
        return Err("Incomplete or unsupported team resource".into());
    }
    let mut paths = BTreeSet::new();
    let mut role_positions = [usize::MAX; 82];
    let mut counts = [0; 3];
    for (position, file) in envelope.files.iter().enumerate() {
        if file.path.is_empty()
            || file.path.contains(['\\', ':'])
            || !file.path.ends_with(".md")
            || !Path::new(&file.path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            || !paths.insert(file.path.as_str())
            || !file.body.starts_with("# ")
        {
            return Err(format!(
                "Invalid or duplicate team resource path/body: {}",
                file.path
            ));
        }
        if let Some(name) = file.path.strip_prefix("roles/") {
            let index = name
                .split_once('_')
                .and_then(|(index, _)| index.parse::<usize>().ok())
                .filter(|index| *index < 82)
                .ok_or("Invalid packaged role index")?;
            if role_positions[index] != usize::MAX
                || !file
                    .body
                    .lines()
                    .next()
                    .unwrap()
                    .contains(&format!("[plan-ref: agent-teams/role/{index}]"))
            {
                return Err("Duplicate or mismatched packaged role identity".into());
            }
            role_positions[index] = position;
        } else if file.path.starts_with("industries/") {
            counts[0] += 1;
        } else if file.path.starts_with("company_roles/") {
            counts[1] += 1;
        } else if file.path == "rust/agent_teams.md" {
            counts[2] += 1;
        } else {
            return Err("Unknown packaged document family".into());
        }
    }
    if role_positions.contains(&usize::MAX) || counts != [10, 3, 1] {
        return Err("Incomplete packaged document families".into());
    }
    for file in envelope.files.iter().filter(|file| {
        file.path.starts_with("industries/")
            || file.path.starts_with("company_roles/")
            || file.path == "rust/agent_teams.md"
    }) {
        for link in file.body.split("](").skip(1) {
            let target = link
                .split(')')
                .next()
                .ok_or("Invalid packaged document link")?
                .split('#')
                .next()
                .unwrap()
                .replace("%20", " ");
            if target.is_empty() || target.starts_with("https:") {
                continue;
            }
            // Init generates this workflow entry point beside the shipped docs.
            if file.path == "rust/agent_teams.md" && target == "../../AGENTS.md" {
                continue;
            }
            let resolved = resolve_packaged_link(&file.path, &target)?;
            let shipped_directory = target.ends_with('/')
                && paths
                    .iter()
                    .any(|path| path.starts_with(&format!("{resolved}/")));
            if !paths.contains(resolved.as_str()) && !shipped_directory {
                return Err(format!("Unresolved packaged link: {}/{target}", file.path));
            }
        }
    }
    let pool = PristinePoolSeed::from_bytes(envelope.seeds.agents, envelope.seeds.payload)
        .map_err(|error| format!("Invalid packaged pool seed: {error}"))?;
    Ok(Templates {
        files: envelope.files,
        role_positions,
        pool,
    })
}

fn resolve_packaged_link<'a>(source: &'a str, target: &'a str) -> Result<String, String> {
    if target.is_empty() || target.starts_with('/') || target.contains(['\\', ':', '\0']) {
        return Err("Invalid packaged document link".into());
    }
    // Manifest keys are slash-separated names, independent of the host filesystem.
    let mut components: Vec<_> = source.split('/').collect();
    components.pop();
    for component in target.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if components.pop().is_none() {
                    return Err("Packaged link escapes documents".into());
                }
            }
            name => components.push(name),
        }
    }
    Ok(components.join("/"))
}

#[cfg(test)]
#[path = "team_template_resources_tests.rs"]
mod tests;
