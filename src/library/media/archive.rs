use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use super::{image_dimensions, is_image_file, page_too_large, MAX_PAGE_BYTES};
use crate::error::Result;
use crate::library::ordering::compare_numerically;

/// Extract list of image filenames from an archive (ZIP, RAR, 7z)
/// Uses spawn_blocking to avoid blocking the async runtime
pub(in crate::library) async fn image_list(archive_path: &Path) -> Result<Vec<String>> {
    let path = archive_path.to_path_buf();

    tokio::task::spawn_blocking(move || {
        use std::io::Seek;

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
            ZipIndex::open(file.try_clone()?)
                .map(|zip| zip.members.into_iter().map(|member| member.name).collect())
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

        images.sort_by(|a, b| compare_numerically(a, b));

        Ok(images)
    })
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Task join error: {}", e)))?
}

/// ZIP members located through the central directory, like Mango's ZIP reader.
/// libarchive instead reads the local header in front of every member, which
/// costs one disk seek per page.
struct ZipIndex {
    archive: rawzip::ZipArchive<rawzip::FileReader>,
    members: Vec<ZipMember>,
}

struct ZipMember {
    name: String,
    location: rawzip::ZipArchiveEntryWayfinder,
    method: rawzip::CompressionMethod,
    encrypted: bool,
}

impl ZipIndex {
    /// Returns `None` (use libarchive) for damaged directories and for names
    /// libarchive may report differently: page names must mean the same member
    /// to both readers.
    fn open(file: std::fs::File) -> Option<Self> {
        let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
        let archive = rawzip::ZipArchive::from_file(file, &mut buffer).ok()?;
        let mut members = Vec::new();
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
            members.push(ZipMember {
                name: name.to_string(),
                location: entry.wayfinder(),
                method: entry.compression_method(),
                encrypted: entry.flags().is_encrypted(),
            });
        }
        (members.len() as u64 == archive.entries_hint()).then_some(Self { archive, members })
    }

    /// Read at most `limit` bytes of a member. Reading to the end also checks
    /// its size and CRC. `None` means libarchive should try instead.
    fn read(&self, member: &ZipMember, limit: u64) -> Option<Vec<u8>> {
        if member.encrypted {
            return None;
        }
        let entry = self.archive.get_entry(member.location).ok()?;
        let mut data = Vec::new();
        match member.method {
            rawzip::CompressionMethod::STORE => entry
                .verifying_reader(entry.reader())
                .take(limit)
                .read_to_end(&mut data),
            rawzip::CompressionMethod::DEFLATE => entry
                .verifying_reader(flate2::read::DeflateDecoder::new(entry.reader()))
                .take(limit)
                .read_to_end(&mut data),
            _ => return None,
        }
        .ok()?;
        Some(data)
    }
}

/// Dimensions of ZIP pages, read from the start of each image. Pages that need
/// a full read, and all pages of other archives, are `None`.
pub(super) async fn zip_page_dimensions(
    archive_path: &Path,
    image_names: &[String],
) -> Result<Vec<Option<(u32, u32)>>> {
    /// Large enough for the headers of ordinary images, metadata included.
    const HEADER_BYTES: u64 = 64 * 1024;

    let path = archive_path.to_path_buf();
    let names = image_names.to_vec();

    tokio::task::spawn_blocking(move || {
        let Some(zip) = ZipIndex::open(std::fs::File::open(&path)?) else {
            return Ok(vec![None; names.len()]);
        };
        let members: HashMap<&str, &ZipMember> = zip
            .members
            .iter()
            .rev() // libarchive extracts the first of duplicate names
            .map(|member| (member.name.as_str(), member))
            .collect();
        Ok(names
            .iter()
            .map(|name| image_dimensions(&zip.read(members.get(name.as_str())?, HEADER_BYTES)?))
            .collect())
    })
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Task join error: {}", e)))?
}

/// Collects a page from libarchive, and stops it when the page gets too large.
#[derive(Default)]
struct LimitedPage {
    data: Vec<u8>,
    too_large: bool,
}

impl std::io::Write for LimitedPage {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if (self.data.len() + bytes.len()) as u64 > MAX_PAGE_BYTES {
            self.too_large = true;
            return Err(std::io::Error::other("page too large"));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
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
        let page = ZipIndex::open(file.try_clone()?).and_then(|zip| {
            let member = zip.members.iter().find(|member| member.name == name)?;
            zip.read(member, MAX_PAGE_BYTES + 1)
        });
        if let Some(page) = page {
            if page.len() as u64 > MAX_PAGE_BYTES {
                return Err(page_too_large(&name));
            }
            return Ok(page);
        }

        let mut page = LimitedPage::default();
        let extracted = compress_tools::uncompress_archive_file(file, &mut page, &name);
        if page.too_large {
            return Err(page_too_large(&name));
        }
        extracted.map_err(|e| {
            crate::error::Error::Internal(format!("Failed to extract {}: {}", name, e))
        })?;

        Ok(page.data)
    })
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Task join error: {}", e)))?
}

#[cfg(test)]
mod tests {
    use super::{extract_image_from_archive, image_list, zip_page_dimensions};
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

    fn zip_with(pages: &[(&str, rawzip::CompressionMethod, &[u8])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut bytes);
        for (name, method, data) in pages {
            let (mut entry, config) = archive
                .new_file(name)
                .compression_method(*method)
                .start()
                .unwrap();
            let descriptor = if *method == rawzip::CompressionMethod::DEFLATE {
                let encoder =
                    flate2::write::DeflateEncoder::new(&mut entry, flate2::Compression::default());
                let mut writer = config.wrap(encoder);
                writer.write_all(data).unwrap();
                let (encoder, descriptor) = writer.finish().unwrap();
                encoder.finish().unwrap();
                descriptor
            } else {
                let mut writer = config.wrap(&mut entry);
                writer.write_all(data).unwrap();
                writer.finish().unwrap().1
            };
            entry.finish(descriptor).unwrap();
        }
        archive.finish().unwrap();
        bytes
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut data = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(width, height, |x, y| {
            // Noise, so that the file stays larger than the header read.
            let seed = (x * 7919 + y * 104_729).wrapping_mul(2_654_435_761);
            image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
        })
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
        data.into_inner()
    }

    #[tokio::test]
    async fn zip_pages_are_read_without_visiting_earlier_members() {
        use rawzip::CompressionMethod as Method;
        let (first, second, third) = (png(30, 20), png(20, 30), png(40, 10));
        let mut bytes = zip_with(&[
            ("1.png", Method::STORE, &first),
            ("2.png", Method::STORE, &second),
            ("3.png", Method::DEFLATE, &third),
        ]);
        // Only a reader that walks the archive from the start needs this header.
        bytes[..4].fill(0);
        let (_dir, path) = write_zip(&bytes);
        for (name, expected) in [("2.png", &second), ("3.png", &third)] {
            let page = extract_image_from_archive(&path, name).await.unwrap();
            assert_eq!(&page, expected);
        }
    }

    #[tokio::test]
    async fn zip_dimensions_come_from_the_start_of_each_page() {
        use rawzip::CompressionMethod as Method;
        let large = png(400, 300);
        assert!(large.len() > 2 * 64 * 1024);
        let mut bytes = zip_with(&[
            ("1.png", Method::STORE, &large),
            ("2.png", Method::DEFLATE, &png(20, 30)),
            ("3.png", Method::STORE, b"not an image"),
        ]);
        // Damage the end of the first page: its header is still enough.
        let end = 30 + "1.png".len() + large.len();
        bytes[end - 1000..end].fill(0);
        let (_dir, path) = write_zip(&bytes);
        let names = ["2.png", "1.png", "3.png", "absent.png"].map(String::from);
        assert_eq!(
            zip_page_dimensions(&path, &names).await.unwrap(),
            [Some((20, 30)), Some((400, 300)), None, None]
        );
    }

    #[tokio::test]
    async fn dimensions_of_other_archives_are_left_to_the_full_read() {
        let (_dir, path) = write_zip(b"Rar!\x1a\x07\x00 not a zip");
        let names = ["1.png".to_string()];
        assert_eq!(zip_page_dimensions(&path, &names).await.unwrap(), [None]);
    }

    #[tokio::test]
    async fn pages_that_unpack_to_too_much_are_refused() {
        use rawzip::CompressionMethod as Method;
        let page = vec![0; super::MAX_PAGE_BYTES as usize + 1];
        let bytes = zip_with(&[
            ("1.png", Method::DEFLATE, &page),
            ("2.png", Method::DEFLATE, &page[1..]),
        ]);
        assert!(bytes.len() < 1024 * 1024);
        let (_dir, path) = write_zip(&bytes);
        let error = |result: crate::error::Result<Vec<u8>>| result.unwrap_err().to_string();
        assert!(error(extract_image_from_archive(&path, "1.png").await).contains("larger than"));
        let largest = extract_image_from_archive(&path, "2.png").await.unwrap();
        assert_eq!(largest.len() as u64, super::MAX_PAGE_BYTES);

        // A backslash in any name leaves the whole archive to libarchive.
        let bytes = zip_with(&[
            ("1.png", Method::DEFLATE, &page),
            ("2.png", Method::DEFLATE, &page[1..]),
            ("a\\b.txt", Method::STORE, b""),
        ]);
        let (_dir, path) = write_zip(&bytes);
        assert!(error(extract_image_from_archive(&path, "1.png").await).contains("larger than"));
        let largest = extract_image_from_archive(&path, "2.png").await.unwrap();
        assert_eq!(largest.len() as u64, super::MAX_PAGE_BYTES);
    }
}
