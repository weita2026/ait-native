//! Stage the one-file provider conversion under its caller's native write lock.
use super::*;

/// Rows were decoded with this declared file layout before admission. Only the
/// provider byte changes; payload locators and every other record byte stay put.
pub(super) fn convert_rows(file: &BinaryFileId, rows: &mut [Vec<u8>]) -> StoreResult<()> {
    match file.layout_id() {
        1 => {
            for row in rows {
                if row.len() != 16 {
                    return Err(invalid("Invalid Agent record width"));
                }
                match row[1] {
                    0 | 1 => {}
                    3 => row[1] = 2,
                    _ => return Err(invalid("Invalid layout 1 Agent provider")),
                }
            }
            Ok(())
        }
        2 => Ok(()),
        _ => Err(invalid("Unsupported Agent file layout")),
    }
}
