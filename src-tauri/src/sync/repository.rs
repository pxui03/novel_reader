use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app::{AppError, AppResult};

use super::{
    domain::{resolve, Resolution},
    protocol::ProgressDto,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ApplyResult {
    Applied { revision: i64 },
    HostWins { revision: i64 },
    Conflict { conflict_id: String },
    UnmatchedBook,
    UnmatchedChapter,
}

pub(crate) fn apply_client_progress(
    conn: &mut Connection,
    progress: &ProgressDto,
) -> AppResult<ApplyResult> {
    if let Some(revision) = conn
        .query_row(
            "SELECT revision FROM sync_mutations WHERE mutation_id=?",
            [&progress.mutation_id],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(ApplyResult::Applied { revision });
    }

    let Some(book_id) = conn
        .query_row(
            "SELECT id FROM books WHERE fingerprint=?",
            [&progress.book_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(ApplyResult::UnmatchedBook);
    };
    let Some(chapter_id) = conn
        .query_row(
            "SELECT id FROM chapters WHERE book_id=? AND fingerprint=?",
            params![book_id, progress.chapter_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(ApplyResult::UnmatchedChapter);
    };
    let revision = conn
        .query_row(
            "SELECT revision FROM sync_progress WHERE book_fingerprint=?",
            [&progress.book_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0);
    let host_dirty = conn
        .query_row(
            "SELECT sync_dirty != 0 FROM playback_state WHERE book_id=?",
            [book_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false);

    match resolve(host_dirty, true, revision, progress.base_revision) {
        Resolution::UseClient => {
            let next_revision = revision + 1;
            let encoded = serde_json::to_string(progress)
                .map_err(|error| AppError::Message(error.to_string()))?;
            let tx = conn.transaction()?;
            tx.execute(
                r#"INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_base_revision)
                   VALUES(?,?,?,?,?,?,?,?,?,0,?)
                   ON CONFLICT(book_id) DO UPDATE SET chapter_id=excluded.chapter_id,paragraph_index=excluded.paragraph_index,chapter_progress=excluded.chapter_progress,reading_mode=excluded.reading_mode,segment_index=excluded.segment_index,segment_time=excluded.segment_time,speed=excluded.speed,updated_at=excluded.updated_at,sync_dirty=0,sync_base_revision=excluded.sync_base_revision"#,
                params![book_id,chapter_id,progress.paragraph_index,progress.chapter_progress.clamp(0.0,1.0),progress.reading_mode,progress.segment_index,progress.segment_time,progress.speed,progress.updated_at,next_revision],
            )?;
            tx.execute(
                "INSERT INTO sync_progress(book_fingerprint,revision,progress_json,updated_at) VALUES(?,?,?,?) ON CONFLICT(book_fingerprint) DO UPDATE SET revision=excluded.revision,progress_json=excluded.progress_json,updated_at=excluded.updated_at",
                params![progress.book_fingerprint,next_revision,encoded,progress.updated_at],
            )?;
            tx.execute(
                "INSERT INTO sync_mutations(mutation_id,book_fingerprint,revision,applied_at) VALUES(?,?,?,?)",
                params![progress.mutation_id,progress.book_fingerprint,next_revision,Utc::now().to_rfc3339()],
            )?;
            tx.commit()?;
            Ok(ApplyResult::Applied {
                revision: next_revision,
            })
        }
        Resolution::UseHost | Resolution::NoChange => Ok(ApplyResult::HostWins { revision }),
        Resolution::Conflict => {
            let conflict_id = Uuid::new_v4().to_string();
            let client = serde_json::to_string(progress)
                .map_err(|error| AppError::Message(error.to_string()))?;
            let host: String = conn
                .query_row(
                    "SELECT progress_json FROM sync_progress WHERE book_fingerprint=?",
                    [&progress.book_fingerprint],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or_else(|| "null".into());
            conn.execute(
                "INSERT INTO sync_conflicts(id,book_fingerprint,host_progress_json,client_progress_json,created_at) VALUES(?,?,?,?,?)",
                params![conflict_id,progress.book_fingerprint,host,client,Utc::now().to_rfc3339()],
            )?;
            Ok(ApplyResult::Conflict { conflict_id })
        }
    }
}

pub(crate) fn host_snapshot(
    conn: &mut Connection,
    book_fingerprint: &str,
) -> AppResult<Option<(ProgressDto, i64)>> {
    let row = conn.query_row(
        r#"SELECT c.fingerprint,ps.paragraph_index,ps.chapter_progress,ps.reading_mode,ps.segment_index,ps.segment_time,ps.speed,ps.updated_at,ps.sync_dirty,
                  COALESCE((SELECT revision FROM sync_progress WHERE book_fingerprint=b.fingerprint),0)
           FROM books b JOIN playback_state ps ON ps.book_id=b.id JOIN chapters c ON c.id=ps.chapter_id
           WHERE b.fingerprint=? AND c.fingerprint IS NOT NULL"#,
        [book_fingerprint],
        |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,f64>(2)?,row.get::<_,String>(3)?,row.get::<_,i64>(4)?,row.get::<_,f64>(5)?,row.get::<_,f64>(6)?,row.get::<_,String>(7)?,row.get::<_,bool>(8)?,row.get::<_,i64>(9)?)),
    ).optional()?;
    let Some((
        chapter_fingerprint,
        paragraph_index,
        chapter_progress,
        reading_mode,
        segment_index,
        segment_time,
        speed,
        updated_at,
        dirty,
        revision,
    )) = row
    else {
        return Ok(None);
    };
    if !dirty {
        if let Some((encoded, stored_revision)) = conn
            .query_row(
                "SELECT progress_json,revision FROM sync_progress WHERE book_fingerprint=?",
                [book_fingerprint],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
        {
            let dto = serde_json::from_str(&encoded)
                .map_err(|error| AppError::Message(error.to_string()))?;
            return Ok(Some((dto, stored_revision)));
        }
    }
    let next_revision = revision + 1;
    let dto = ProgressDto {
        book_fingerprint: book_fingerprint.to_owned(),
        chapter_fingerprint,
        paragraph_index,
        chapter_progress,
        reading_mode,
        segment_index,
        segment_time,
        speed,
        base_revision: next_revision,
        mutation_id: Uuid::new_v4().to_string(),
        updated_at,
    };
    let encoded =
        serde_json::to_string(&dto).map_err(|error| AppError::Message(error.to_string()))?;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO sync_progress(book_fingerprint,revision,progress_json,updated_at) VALUES(?,?,?,?) ON CONFLICT(book_fingerprint) DO UPDATE SET revision=excluded.revision,progress_json=excluded.progress_json,updated_at=excluded.updated_at",
        params![book_fingerprint,next_revision,encoded,dto.updated_at],
    )?;
    tx.execute(
        "UPDATE playback_state SET sync_dirty=0,sync_base_revision=? WHERE book_id=(SELECT id FROM books WHERE fingerprint=?)",
        params![next_revision,book_fingerprint],
    )?;
    tx.commit()?;
    Ok(Some((dto, next_revision)))
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};

    use super::*;
    use crate::{app::init_db, fingerprint, sync::protocol::ProgressDto};

    #[test]
    fn retrying_a_client_mutation_does_not_create_another_revision() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let book_fingerprint = fingerprint::book_fingerprint(b"same book");
        let chapter_fingerprint = fingerprint::chapter_fingerprint(0, "Chapter", "Body");
        conn.execute(
            "INSERT INTO books(title,format,source_path,updated_at,fingerprint) VALUES('Book','txt','book.txt','now',?)",
            [&book_fingerprint],
        ).unwrap();
        let book_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,'Chapter',0,'Body',?)",
            params![book_id, chapter_fingerprint],
        ).unwrap();
        let progress = ProgressDto {
            book_fingerprint,
            chapter_fingerprint,
            paragraph_index: 2,
            chapter_progress: 0.4,
            reading_mode: "scroll".into(),
            segment_index: 3,
            segment_time: 0.0,
            speed: 1.0,
            base_revision: 0,
            mutation_id: "mutation-1".into(),
            updated_at: "2026-06-20T00:00:00Z".into(),
        };

        let first = apply_client_progress(&mut conn, &progress).unwrap();
        let retry = apply_client_progress(&mut conn, &progress).unwrap();

        assert_eq!(first, ApplyResult::Applied { revision: 1 });
        assert_eq!(retry, ApplyResult::Applied { revision: 1 });
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM sync_mutations", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}
