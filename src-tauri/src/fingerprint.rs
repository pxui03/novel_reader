use sha2::{Digest, Sha256};

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
        hash.update([0]);
    }
    hex::encode(hash.finalize())
}

pub fn book_fingerprint(bytes: &[u8]) -> String {
    sha256_hex(&[bytes])
}

pub fn chapter_fingerprint(position: i64, title: &str, content: &str) -> String {
    let position = position.to_string();
    let title = title.trim();
    let content = content.replace("\r\n", "\n").replace('\r', "\n");
    sha256_hex(&[
        position.as_bytes(),
        title.as_bytes(),
        content.trim().as_bytes(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_fingerprint_is_stable_and_content_sensitive() {
        assert_eq!(book_fingerprint(b"same"), book_fingerprint(b"same"));
        assert_ne!(book_fingerprint(b"same"), book_fingerprint(b"different"));
        assert_eq!(book_fingerprint(b"same").len(), 64);
    }

    #[test]
    fn chapter_fingerprint_normalizes_line_endings_but_keeps_position() {
        assert_eq!(
            chapter_fingerprint(0, " 第一章 ", "甲\r\n\r\n乙"),
            chapter_fingerprint(0, "第一章", "甲\n\n乙")
        );
        assert_ne!(
            chapter_fingerprint(0, "第一章", "甲\n\n乙"),
            chapter_fingerprint(1, "第一章", "甲\n\n乙")
        );
    }
}
