use std::path::Path;

use super::is_image_file;
use crate::error::Result;

/// Extract list of image filenames from an archive (ZIP, RAR, 7z)
/// Uses spawn_blocking to avoid blocking the async runtime
pub(in crate::library) async fn image_list(archive_path: &Path) -> Result<Vec<String>> {
    let path = archive_path.to_path_buf();

    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Seek};

        let mut file = std::fs::File::open(&path)?;
        // compress-tools enables libarchive's "raw" fallback: arbitrary data can
        // otherwise appear to be a valid archive with no image entries.
        let mut magic = [0; 8];
        if let Err(error) = file.read_exact(&mut magic) {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                return Err(crate::error::Error::Archive(
                    compress_tools::Error::Extraction("Unrecognized archive format".to_string()),
                ));
            }
            return Err(error.into());
        }
        let zip = matches!(&magic[..4], b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08");
        let rar =
            magic.starts_with(b"Rar!\x1a\x07\x00") || magic.starts_with(b"Rar!\x1a\x07\x01\x00");
        let seven_zip = magic.starts_with(b"7z\xbc\xaf\x27\x1c");
        let is_zip_path = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("zip") || extension.eq_ignore_ascii_case("cbz")
            });
        if !(zip || (!is_zip_path && (rar || seven_zip))) {
            return Err(crate::error::Error::Archive(
                compress_tools::Error::Extraction("Unrecognized archive format".to_string()),
            ));
        }
        let central_names = if zip {
            central_directory_names(file.try_clone()?)
        } else {
            None
        };
        let files = match central_names {
            Some(names) => names,
            None => {
                file.rewind()?;
                compress_tools::list_archive_files(file).map_err(crate::error::Error::Archive)?
            }
        };

        let mut images: Vec<String> = files
            .into_iter()
            .filter(|name| is_image_file(name))
            .collect();

        // Sort naturally (Chapter 2 before Chapter 10)
        images.sort_by(|a, b| natord::compare(a, b));

        Ok(images)
    })
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Task join error: {}", e)))?
}

/// List ZIP member names from the central directory, like Mango's ZIP reader.
/// libarchive instead reads the local header in front of every member, which
/// costs one disk seek per page.
///
/// Pages are extracted by libarchive by name, so return `None` (use libarchive)
/// for damaged directories and for names libarchive may report differently.
fn central_directory_names(file: std::fs::File) -> Option<Vec<String>> {
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let archive = rawzip::ZipArchive::from_file(file, &mut buffer).ok()?;
    let mut names = Vec::new();
    let mut entries = archive.entries(&mut buffer);
    while let Some(entry) = entries.next_entry().ok()? {
        let path = entry.file_path();
        let name = std::str::from_utf8(path.as_bytes()).ok()?;
        if name.contains('\\')
            || entry
                .extra_fields()
                .any(|(id, _)| id == rawzip::extra_fields::ExtraFieldId::INFO_ZIP_UNICODE_PATH)
        {
            return None;
        }
        names.push(name.to_string());
    }
    (names.len() as u64 == archive.entries_hint()).then_some(names)
}

/// Extract a single image from archive (ZIP, RAR, 7z)
/// Uses spawn_blocking to avoid blocking the async runtime
pub(super) async fn extract_image_from_archive(
    archive_path: &Path,
    image_name: &str,
) -> Result<Vec<u8>> {
    let path = archive_path.to_path_buf();
    let name = image_name.to_string();

    tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(&path)?;
        let mut buffer = Vec::new();

        compress_tools::uncompress_archive_file(file, &mut buffer, &name).map_err(|e| {
            crate::error::Error::Internal(format!("Failed to extract {}: {}", name, e))
        })?;

        Ok(buffer)
    })
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Task join error: {}", e)))?
}

#[cfg(test)]
mod tests {
    use super::{extract_image_from_archive, image_list};
    use std::io::Write;
    use std::path::PathBuf;

    fn payload(name: &str) -> &[u8] {
        name.rsplit('/').next().unwrap().as_bytes()
    }

    fn zip_bytes(names: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut bytes);
        for name in names {
            let (mut entry, config) = archive.new_file(name).start().unwrap();
            let mut writer = config.wrap(&mut entry);
            writer.write_all(payload(name)).unwrap();
            let (_, descriptor) = writer.finish().unwrap();
            entry.finish(descriptor).unwrap();
        }
        archive.finish().unwrap();
        bytes
    }

    fn write_zip(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Chapter.cbz");
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    #[tokio::test]
    async fn zip_pages_are_listed_without_visiting_each_member() {
        let mut bytes = zip_bytes(&["頁/10.png", "頁/2.png", "ComicInfo.xml"]);
        let (_dir, path) = write_zip(&bytes);
        let pages = image_list(&path).await.unwrap();
        assert_eq!(pages, ["頁/2.png", "頁/10.png"]);
        for page in &pages {
            let data = extract_image_from_archive(&path, page).await.unwrap();
            assert_eq!(data, payload(page));
        }

        // Erase every local header but the first: only a reader that seeks to
        // each member can notice.
        let headers: Vec<usize> = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, window)| window == b"PK\x03\x04")
            .map(|(offset, _)| offset)
            .collect();
        assert_eq!(headers.len(), 3);
        for offset in &headers[1..] {
            bytes[*offset..offset + 4].fill(0);
        }
        let (_dir, path) = write_zip(&bytes);
        assert_eq!(image_list(&path).await.unwrap(), pages);
    }

    #[tokio::test]
    async fn pages_with_backslash_names_can_be_extracted_as_listed() {
        // Mark the member as made by DOS, where libarchive rewrites backslashes.
        let name = "Chapter/1.png";
        let mut bytes = zip_bytes(&[name]);
        let directory = bytes
            .windows(4)
            .position(|window| window == b"PK\x01\x02")
            .unwrap();
        bytes[directory + 5] = 0;
        while let Some(offset) = bytes.windows(8).position(|window| window == b"Chapter/") {
            bytes[offset + 7] = b'\\';
        }
        let (_dir, path) = write_zip(&bytes);

        let pages = image_list(&path).await.unwrap();
        assert_eq!(pages.len(), 1);
        let data = extract_image_from_archive(&path, &pages[0]).await.unwrap();
        assert_eq!(data, payload(name));
    }
}
