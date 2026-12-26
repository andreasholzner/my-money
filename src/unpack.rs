//! A zip of documents uploaded whole, such as a bank's "Dokumentenmappe"
//! (US-91): each file in it is taken as if uploaded on its own, named by its
//! path in the zip. The zip itself is never kept.

use std::io::{Cursor, Read};

use axum::body::Bytes;
use my_money_types::Refusal;

/// One file of an upload: the uploaded file itself, or one file in it if it
/// is a zip.
#[derive(Debug, PartialEq)]
pub struct File {
    /// Its name: as uploaded, or its path in the zip.
    pub name: String,
    /// Whether it came out of a zip.
    pub in_zip: bool,
    /// Its bytes, or why they are not read.
    pub content: Result<Bytes, Refusal>,
}

/// The files the upload `bytes` named `name` holds: itself, or each file in
/// it, in the zip's order, if it is a zip. Of a zip, a file that is not a
/// PDF, a zip in it and a file that cannot be read are not read; a zip that
/// cannot be opened is not read at all.
pub fn files_in(name: &str, bytes: Bytes) -> Vec<File> {
    let itself = |content| {
        vec![File {
            name: name.to_string(),
            in_zip: false,
            content,
        }]
    };
    if !is_zip(&bytes) {
        return itself(Ok(bytes));
    }
    match zip::ZipArchive::new(Cursor::new(&bytes[..])) {
        Ok(mut zip) => (0..zip.len())
            .filter_map(|index| in_zip(&mut zip, index))
            .collect(),
        Err(error) => {
            tracing::warn!("The uploaded zip {name:?} cannot be opened: {error}");
            itself(Err(Refusal::BrokenZip))
        }
    }
}

/// The file at `index` in `zip`, named by its path with `/` between its
/// folders, as zips made on Windows may not have it; `None` for a folder.
fn in_zip(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, index: usize) -> Option<File> {
    let name = match zip.name_for_index(index) {
        Some(Ok(name)) => name.replace('\\', "/"),
        _ => format!("#{}", index + 1),
    };
    if name.ends_with('/') {
        return None;
    }
    let mut content = Vec::new();
    let read = zip
        .by_index(index)
        .and_then(|mut entry| Ok(entry.read_to_end(&mut content)?));
    let content = match read {
        Ok(_) if is_zip(&content) => Err(Refusal::ZipInZip),
        Ok(_) if !crate::statements::is_pdf(&content) => Err(Refusal::NotPdfInZip),
        Ok(_) => Ok(Bytes::from(content)),
        Err(error) => {
            tracing::warn!("{name:?} in an uploaded zip cannot be read: {error}");
            Err(Refusal::BrokenZip)
        }
    };
    Some(File {
        name,
        in_zip: true,
        content,
    })
}

/// Whether `bytes` are a zip: one of its local headers first, or the end of
/// an empty one.
fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::zip_of;

    fn file(name: &str, content: Result<&[u8], Refusal>) -> File {
        File {
            name: name.into(),
            in_zip: true,
            content: content.map(Bytes::copy_from_slice),
        }
    }

    #[test]
    fn a_file_that_is_no_zip_is_itself() {
        assert_eq!(
            files_in("januar.pdf", Bytes::from_static(b"%PDF-1.4")),
            vec![File {
                name: "januar.pdf".into(),
                in_zip: false,
                content: Ok(Bytes::from_static(b"%PDF-1.4")),
            }]
        );
    }

    #[test]
    fn a_zip_is_each_file_in_it_by_its_path_with_what_is_no_pdf_not_read() {
        let inner = zip_of(&[("b.pdf", b"%PDF-1.4 b")]);
        let zip = zip_of(&[
            ("a.pdf", b"%PDF-1.4 a"),
            ("Mappe/", b""),
            ("Mappe/liesmich.txt", b"hallo"),
            ("Mappe/alt.zip", &inner),
            ("Windows\\b.pdf", b"%PDF-1.4 b"),
        ]);

        assert_eq!(
            files_in("Dokumentenmappe.zip", Bytes::from(zip)),
            vec![
                file("a.pdf", Ok(b"%PDF-1.4 a")),
                file("Mappe/liesmich.txt", Err(Refusal::NotPdfInZip)),
                file("Mappe/alt.zip", Err(Refusal::ZipInZip)),
                file("Windows/b.pdf", Ok(b"%PDF-1.4 b")),
            ]
        );
    }

    #[test]
    fn a_file_in_a_zip_that_cannot_be_read_is_not_read_the_others_are() {
        let damaged = b"%PDF-1.4 damaged and long enough to be deflated at all";
        let mut zip = zip_of(&[("a.pdf", damaged), ("b.pdf", b"%PDF-1.4 b")]);
        // A byte of a.pdf's deflated data, after its 30-byte header and
        // its name, changed: its checksum no longer holds.
        zip[30 + "a.pdf".len() + 4] ^= 0xff;

        assert_eq!(
            files_in("Mappe.zip", Bytes::from(zip)),
            vec![
                file("a.pdf", Err(Refusal::BrokenZip)),
                file("b.pdf", Ok(b"%PDF-1.4 b")),
            ]
        );
    }

    #[test]
    fn a_zip_that_cannot_be_opened_is_not_read() {
        let mut broken = zip_of(&[("a.pdf", b"%PDF-1.4 a")]);
        broken.truncate(20);

        assert_eq!(
            files_in("kaputt.zip", Bytes::from(broken)),
            vec![File {
                name: "kaputt.zip".into(),
                in_zip: false,
                content: Err(Refusal::BrokenZip),
            }]
        );
    }
}
