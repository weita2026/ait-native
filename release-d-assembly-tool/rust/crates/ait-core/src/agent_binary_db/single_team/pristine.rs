//! Build-time seed generation and fresh-only publication through the normal writer.
use super::*;

#[derive(Debug)]
pub struct PristinePoolSeed {
    agents: Vec<u8>,
    payload: Vec<u8>,
}

impl PristinePoolSeed {
    /// Admit only the complete, unassigned canonical roster. Live pools are never seeds.
    pub fn from_bytes(agents: Vec<u8>, payload: Vec<u8>) -> StoreResult<Self> {
        let file = agents_file();
        let header = crate::binary_db::BIN_FILE_HEADER_BYTES as usize;
        if agents.len() != header + ROSTER.len() * file.record_size() as usize
            || agents[..header] != file.layout_id().to_le_bytes()
            || payload.get(..header) != Some(payload_file().layout_id().to_le_bytes().as_slice())
        {
            return Err(invalid("Invalid pristine Agent seed headers or seat count"));
        }
        let mut end = header;
        for (row, name) in agents[header..]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|row| row.as_slice())
            .zip(ROSTER)
        {
            let (offset, len) = locator(row)?;
            let start =
                usize::try_from(offset).map_err(|_| invalid("Agent seed offset overflow"))?;
            let next = start
                .checked_add(len as usize)
                .ok_or_else(|| invalid("Agent seed range overflow"))?;
            if start != end || next > payload.len() {
                return Err(invalid("Invalid pristine Agent seed payload range"));
            }
            let agent = Agent::decode(file.layout_id(), row, &payload[start..next])?;
            if agent.archived
                || agent.role.is_some()
                || !agent.session.is_empty()
                || agent.name != name
                || row[1] != 0
            {
                return Err(invalid(
                    "Pristine Agent seed differs from the unbound canonical roster",
                ));
            }
            end = next;
        }
        if end != payload.len() {
            return Err(invalid("Pristine Agent seed contains unused payload bytes"));
        }
        Ok(Self { agents, payload })
    }

    pub fn agents(&self) -> &[u8] {
        &self.agents
    }
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Uses the same encoders, descriptors and physical roster as ordinary ensure_pool.
pub fn generate() -> StoreResult<PristinePoolSeed> {
    let file = agents_file();
    let mut agents = file.layout_id().to_le_bytes().to_vec();
    let mut payload = payload_file().layout_id().to_le_bytes().to_vec();
    for name in ROSTER {
        let agent = Agent {
            archived: false,
            role: None,
            name: name.into(),
            session: String::new(),
            provider: SessionProvider::Codex,
        };
        let body = agent.payload()?;
        agents.extend(agent.encode(file.layout_id(), payload.len() as u64, body.len() as u16)?);
        payload.extend(body);
    }
    PristinePoolSeed::from_bytes(agents, payload)
}

/// A validated seed is used only when both authority members are absent under lock.
pub fn ensure_pool(db: &LocalBinaryDbFs, seed: &PristinePoolSeed) -> StoreResult<()> {
    ensure_under_write(
        BinaryDbWriteTxn::begin(db, BinaryDbCommandScope::General)?,
        seed,
    )
}

fn ensure_under_write<F: BinaryDbFsyncPolicy>(
    mut write: BinaryDbWriteTxn<'_, LocalBinaryDbFs, F>,
    seed: &PristinePoolSeed,
) -> StoreResult<()> {
    let root = write.db().authority_root().as_path();
    let agents_exist = write.db().metadata_len(&root.join("agents.bin"))?.is_some();
    let payload_exists = write
        .db()
        .metadata_len(&root.join("agents_payload.bin"))?
        .is_some();
    if agents_exist || payload_exists {
        // Includes incomplete pairs: preserve the established recovery/growth path.
        return ensure_pool_under_write(write);
    }
    let range = write.append_payload(payload_file(), &seed.payload[4..])?;
    if range.payload_offset != u64::from(crate::binary_db::BIN_FILE_HEADER_BYTES) {
        return Err(invalid(
            "Fresh Agent seed payload did not start after its header",
        ));
    }
    write.commit_with_atomic_file_replacement(agents_file(), &seed.agents, "agent-pool")?;
    Ok(())
}

#[cfg(test)]
mod tests;
