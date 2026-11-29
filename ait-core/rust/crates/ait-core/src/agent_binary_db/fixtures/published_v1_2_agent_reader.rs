// Verbatim reader/descriptor excerpts from the published v1.2.0 source.
// https://github.com/weita2026/ait-native/blob/v1.2.0/ait-core/rust/crates/ait-core/src/agent_binary_db.rs
// Git blob: 3be39819ed0915d9164ef1ce21aeedb850447bdb
use crate::binary_db::{BinaryFileId, StoreResult};
pub fn agents_file() -> BinaryFileId {
    BinaryFileId::new("agents.bin", 1, 16)
}
fn invalid(message: &str) -> crate::binary_db::BinaryDbError {
    message.to_string().into()
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub archived: bool,
    pub role: Option<u32>,
    pub name: String,
    pub session: String,
}
impl Agent {
    pub fn decode(row: &[u8], payload: &[u8]) -> StoreResult<Self> {
        if row.len() != 16 || row[0] & 127 != 0 || row[1] & 254 != 0 || payload.len() < 2 {
            return Err(invalid("Invalid Agent record or payload"));
        }
        if usize::from(u16::from_le_bytes(row[2..4].try_into().unwrap())) != payload.len() {
            return Err(invalid("Agent payload length mismatch"));
        }
        let name_len = usize::from(u16::from_le_bytes(payload[..2].try_into().unwrap()));
        if name_len == 0 || name_len > payload.len() - 2 {
            return Err(invalid("Invalid Agent name length"));
        }
        let name = std::str::from_utf8(&payload[2..2 + name_len])
            .map_err(|_| invalid("Invalid Agent name UTF-8"))?
            .to_owned();
        let session = std::str::from_utf8(&payload[2 + name_len..])
            .map_err(|_| invalid("Invalid session UTF-8"))?
            .to_owned();
        if (row[1] & 1 != 0) == session.is_empty() {
            return Err(invalid("Agent session flag mismatch"));
        }
        Ok(Self {
            archived: row[0] != 0,
            role: u32_at(row, 12).checked_sub(1),
            name,
            session,
        })
    }
}
