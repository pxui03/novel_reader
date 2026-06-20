use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Book {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) cover_data: Option<String>,
    pub(crate) format: String,
    pub(crate) fingerprint: Option<String>,
    pub(crate) chapter_count: i64,
    pub(crate) progress: f64,
    pub(crate) updated_at: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Chapter {
    pub(crate) id: i64,
    pub(crate) book_id: i64,
    pub(crate) title: String,
    pub(crate) position: i64,
    pub(crate) content: String,
    pub(crate) narration_instruction: Option<String>,
    pub(crate) fingerprint: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Bookmark {
    pub(crate) id: i64,
    pub(crate) book_id: i64,
    pub(crate) chapter_id: i64,
    pub(crate) offset: i64,
    pub(crate) label: String,
    pub(crate) created_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlaybackState {
    pub(crate) book_id: i64,
    pub(crate) chapter_id: i64,
    pub(crate) paragraph_index: i64,
    pub(crate) chapter_progress: f64,
    pub(crate) reading_mode: String,
    pub(crate) segment_index: i64,
    pub(crate) segment_time: f64,
    pub(crate) speed: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TtsSegment {
    pub(crate) index: usize,
    pub(crate) text: String,
    pub(crate) start_paragraph: usize,
    pub(crate) end_paragraph: usize,
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) cache_key: String,
    pub(crate) cached: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudioEvent {
    pub(crate) kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cached: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CacheStats {
    pub(crate) bytes: u64,
    pub(crate) files: usize,
}

pub(crate) struct ParsedBook {
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) cover_data: Option<String>,
    pub(crate) chapters: Vec<(String, String)>,
}
