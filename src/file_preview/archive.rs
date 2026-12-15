use super::*;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeSet, HashSet};
use std::io::Write;

const MAX_OUTPUT: u64 = 48 * 1024 * 1024;
const MAX_ENTRIES: usize = 2000;

#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    index: usize,
    original: String,
}

#[derive(Clone)]
pub struct Tree {
    bytes: Arc<Vec<u8>>,
    pub entries: Vec<Entry>,
    pub collapsed: HashSet<String>,
    pub selected: Option<usize>,
    pub busy: bool,
    pub status: String,
}

fn safe_name(input: &str) -> Option<String> {
    let path = input.replace('\\', "/");
    if path.len() > 1024
        || path.split('/').count() > 32
        || path
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '\u{202e}' | '\u{202d}'))
        || path
            .split('/')
            .any(|p| matches!(p, "" | "." | "..") || p.ends_with([' ', '.']))
    {
        return None;
    }
    Some(path)
}

fn rar_options() -> rars::ArchiveReadOptions<'static> {
    rars::ArchiveReadOptions::new()
        .with_max_header_count(10000)
        .with_max_header_bytes(8 << 20)
        .with_max_reader_workspace_bytes(128 << 20)
        .with_max_member_output_bytes(MAX_OUTPUT)
        .with_max_total_output_bytes(128 << 20)
        .with_solid_skip_budget(128 << 20)
        .with_max_rar50_dictionary_bytes(64 << 20)
}

fn seven(bytes: &[u8]) -> Result<sevenz_rust2::ArchiveReader<Cursor<&[u8]>>> {
    Ok(sevenz_rust2::ArchiveReader::new_with_memory_limit(
        Cursor::new(bytes),
        sevenz_rust2::Password::empty(),
        64 * 1024,
    )?)
}

impl Tree {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let mut entries = Vec::new();
        let mut folders = BTreeSet::new();
        let mut add = |index, original: String, size, directory| {
            let Some(path) = safe_name(original.trim_end_matches(['/', '\\'])) else {
                return;
            };
            for (i, _) in path.match_indices('/') {
                folders.insert(path[..i].to_owned());
            }
            if directory {
                folders.insert(path);
            } else {
                entries.push(Entry {
                    index,
                    original,
                    path,
                    size,
                });
            }
        };
        let total;
        if bytes.starts_with(b"Rar!") {
            let archive = rars::ArchiveReader::read_with_options(&bytes, rar_options())?;
            total = archive.members().count();
            for (i, file) in archive.members().take(MAX_ENTRIES).enumerate() {
                if !file.meta.is_redirection {
                    add(
                        i,
                        file.meta.name_lossy(),
                        file.meta.unpacked_size,
                        file.meta.is_directory,
                    );
                }
            }
        } else if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
            let archive = seven(&bytes)?;
            total = archive.archive().files.len();
            for (i, file) in archive.archive().files.iter().take(MAX_ENTRIES).enumerate() {
                if !file.is_anti_item {
                    add(i, file.name.clone(), file.size, file.is_directory);
                }
            }
        } else {
            let mut archive = zip::ZipArchive::new(Cursor::new(&bytes))?;
            total = archive.len();
            for i in 0..total.min(MAX_ENTRIES) {
                let file = archive.by_index_raw(i)?;
                if !file.is_symlink() {
                    add(i, file.name().to_owned(), file.size(), file.is_dir());
                }
            }
        }
        for path in folders {
            entries.push(Entry {
                path,
                original: String::new(),
                size: 0,
                index: usize::MAX,
            });
        }
        entries.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
        let status = if total > MAX_ENTRIES {
            format!("First {MAX_ENTRIES} of {total} entries")
        } else {
            format!("{total} entries")
        };
        Ok(Self {
            bytes: Arc::new(bytes),
            entries,
            collapsed: HashSet::new(),
            selected: None,
            busy: false,
            status,
        })
    }
    pub fn input(&self) -> Arc<Vec<u8>> {
        self.bytes.clone()
    }
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        self.index == usize::MAX
    }
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
    fn decode(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            !self.is_folder() && self.size <= MAX_OUTPUT,
            "Select a file under 48 MB."
        );
        let data = if bytes.starts_with(b"Rar!") {
            rars::ArchiveReader::read_with_options(bytes, rar_options())?
                .read_member_at_with_options(self.index, rar_options())?
                .context("No file data")?
        } else if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
            let mut archive = seven(bytes)?;
            let files = &archive.archive().files;
            ensure!(
                files.iter().filter(|f| f.name == self.original).count() == 1,
                "Duplicate archive entry"
            );
            ensure!(
                !archive.archive().is_solid
                    || files
                        .iter()
                        .take(self.index + 1)
                        .fold(0u64, |a, f| a.saturating_add(f.size))
                        <= 128 << 20,
                "Solid block exceeds preview limit"
            );
            archive.read_file(&self.original)?
        } else {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
            let file = archive.by_index(self.index)?;
            ensure!(file.is_file() && !file.is_symlink(), "Not a regular file");
            let mut output = Vec::new();
            file.take(self.size + 1).read_to_end(&mut output)?;
            output
        };
        ensure!(data.len() as u64 == self.size, "Incorrect extracted size");
        Ok(data)
    }
    pub fn extract(&self, bytes: &[u8], dest: &Path) -> Result<()> {
        // Never join archive paths onto the filesystem. Publish only verified bytes at the user's chosen path.
        let data = self.decode(bytes)?;
        let mut temp =
            tempfile::NamedTempFile::new_in(dest.parent().context("Missing output directory")?)?;
        temp.write_all(&data)?;
        temp.persist_noclobber(dest)?;
        Ok(())
    }
}
