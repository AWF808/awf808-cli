//! A directory is uploaded as a single package. Never invoke an archiver,
//! follow a nested link, or silently include unrelated files.
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustix::fs::{self, Dir, Mode, OFlags};
use serde_json::{Value, json};
use zip::{ZipWriter, write::SimpleFileOptions};

const LIMIT: u64 = 4 * 1024 * 1024;
const YAML: u64 = 512 * 1024;
const READ: OFlags = OFlags::RDONLY.union(OFlags::NOFOLLOW).union(OFlags::NONBLOCK).union(OFlags::CLOEXEC);

fn pack(dir: &File, prefix: &str, zip: &mut ZipWriter<Cursor<Vec<u8>>>, files: &mut usize, entries: &mut usize, remaining: &mut u64) -> Result<()> {
    // Access each child relative to its already open directory, even if the
    // original path is exchanged while the package is being read.
    let mut names = vec![];
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_str()?;
        if matches!(name, "." | "..") {
            continue;
        }
        *entries += 1;
        ensure!(*entries <= 256 && !name.starts_with('.') && !name.contains('\\'), "Remove hidden or unsupported entries from {prefix}");
        names.push(name.to_owned());
    }
    names.sort();
    for name in names {
        let path = format!("{prefix}{name}");
        ensure!(path.split('/').count() <= 10, "Package paths may be at most ten levels deep");
        let file = File::from(fs::openat(dir, &name, READ, Mode::empty()).with_context(|| format!("Open {path} without following links"))?);
        let metadata = file.metadata()?;
        if metadata.is_dir() {
            ensure!(
                !prefix.is_empty() || matches!(name.as_str(), "instructions" | "examples" | "tests" | "evals" | "fixtures" | "dependencies"),
                "Remove the unrelated folder {path}"
            );
            pack(&file, &format!("{path}/"), zip, files, entries, remaining)?;
            continue;
        }
        ensure!(metadata.is_file(), "Use regular files only in packages");
        let allowed = if prefix.is_empty() {
            matches!(name.as_str(), "template.yaml" | "README.md" | "CHANGELOG.md" | "LICENSE")
        } else {
            matches!(
                name.rsplit_once('.').map(|(_, ext)| ext),
                Some("md" | "txt" | "yaml" | "yml" | "json" | "patch" | "diff" | "in" | "out" | "bundle" | "csv" | "jsonl")
            )
        };
        ensure!(allowed, "Remove the unrelated file {path}");
        *files += 1;
        ensure!(*files <= 128, "Package contains more than 128 files");
        zip.start_file(path, SimpleFileOptions::default())?;
        let size = std::io::copy(&mut file.take(*remaining + 1), zip)?;
        ensure!(size <= *remaining, "Upload a ZIP no larger than 4 MiB");
        *remaining -= size;
    }
    Ok(())
}

fn read(input: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Source exceeds {limit} bytes");
    Ok(bytes)
}

pub fn load(source: &str) -> Result<Value> {
    if source == "-" {
        return Ok(json!({"yaml":String::from_utf8(read(std::io::stdin().lock(), YAML)?)?}));
    }
    if source.contains("://") {
        let url = reqwest::Url::parse(source)?;
        ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.port().is_none(),
            "Use a public https://github.com link without credentials, a query or a fragment"
        );
        return Ok(json!({"github":source}));
    }
    let path = Path::new(source);
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !matches!(extension.as_str(), "yaml" | "yml" | "zip")
        && !source.is_empty()
        && source.chars().all(|c| c.is_ascii_alphanumeric() || "-_/.@".contains(c))
        && !source.starts_with(['.', '/'])
        && !path.is_symlink()
        && !path.try_exists()?
    {
        return Ok(json!({"catalog":source}));
    }
    let file = File::from(fs::open(path, READ, Mode::empty()).with_context(|| format!("Open {source} without following links"))?);
    let metadata = file.metadata()?;
    let bytes = if metadata.is_dir() {
        let mut writer = ZipWriter::new(Cursor::new(vec![]));
        let mut remaining = LIMIT;
        pack(&file, "", &mut writer, &mut 0, &mut 0, &mut remaining)?;
        let bytes = writer.finish()?.into_inner();
        ensure!(bytes.len() as u64 <= LIMIT, "Upload a ZIP no larger than 4 MiB");
        bytes
    } else {
        ensure!(metadata.is_file(), "Choose a regular file or package directory");
        ensure!(matches!(extension.as_str(), "yaml" | "yml" | "zip"), "Choose a .yaml, .yml or .zip file");
        if extension != "zip" {
            return Ok(json!({"yaml":String::from_utf8(read(file, YAML)?)?}));
        }
        read(file, LIMIT)?
    };
    Ok(json!({"zip_base64":STANDARD.encode(bytes)}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn recognized_sources_and_limits() {
        assert_eq!(load("editor/demo").unwrap()["catalog"], "editor/demo");
        let url = "https://github.com/editor/demo/tree/main/one";
        assert_eq!(load(url).unwrap()["github"], url);
        assert!(load("https://github.com.example.test/owner/folder").is_err());
        assert!(load("https://someone@github.com/owner/folder").is_err());
        assert!(load("missing-file.yaml").is_err());
        assert!(read(b"123".as_slice(), 2).is_err());
    }

    #[test]
    fn author_directory_is_a_deterministic_package_without_links_or_dotfiles() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().to_str().unwrap();
        let yaml = root.path().join("template.yaml");
        std::fs::write(&yaml, "kind: Agent").unwrap();
        let encoded = load(source).unwrap();
        assert_eq!(load(source).unwrap(), encoded);
        let bytes = STANDARD.decode(encoded["zip_base64"].as_str().unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut content = String::new();
        zip.by_name("template.yaml").unwrap().read_to_string(&mut content).unwrap();
        assert_eq!(content, "kind: Agent");
        let link = root.path().join("README.md");
        symlink(&yaml, &link).unwrap();
        assert!(load(source).is_err());
        assert!(load(link.to_str().unwrap()).is_err());
        std::fs::remove_file(link).unwrap();
        std::fs::write(root.path().join(".env"), "unrelated").unwrap();
        assert!(load(source).is_err());
        assert!(load(root.path().join(".env").to_str().unwrap()).is_err());
    }
}
