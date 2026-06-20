use serde::{Deserialize, Serialize};

pub(crate) const SYNC_PROTOCOL_VERSION: u16 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProgressDto {
    pub(crate) book_fingerprint: String,
    pub(crate) chapter_fingerprint: String,
    pub(crate) paragraph_index: i64,
    pub(crate) chapter_progress: f64,
    pub(crate) reading_mode: String,
    pub(crate) segment_index: i64,
    pub(crate) segment_time: f64,
    pub(crate) speed: f64,
    pub(crate) base_revision: i64,
    pub(crate) mutation_id: String,
    pub(crate) updated_at: String,
}
