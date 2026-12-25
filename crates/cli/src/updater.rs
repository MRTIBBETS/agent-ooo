use anyhow::Context;
use colored::Colorize;
use self_update::backends::github::ReleaseList;
use self_update::update::{Release, ReleaseAsset};
use sha2::{Digest, Sha256};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

pub const REPO_OWNER: &str = "mrtibbets";
pub const REPO_NAME: &str = "agent-ooo";
pub const UNIX_BINARIES: [&str; 3] = ["agent-ooo", "ooo", "agent-ooo-mcp"];
pub const WINDOWS_BINARIES: [&str; 3] = ["agent-ooo.exe", "ooo.exe", "agent-ooo-mcp.exe"];
pub const MAX_CHECKSUM_BYTES: u64 = 64 * 1024;
pub const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

const SHA256_HEX_LEN: usize = 64;
const HASH_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct SelectedAssets<'a> {
    pub archive: &'a ReleaseAsset,
    pub per_archive_checksum: Option<&'a ReleaseAsset>,
    pub sums_checksum: Option<&'a ReleaseAsset>,
}

impl<'a> SelectedAssets<'a> {
    /// Returns the preferred checksum asset (`<archive>.sha256` first, then `SHA256SUMS`)
    /// along with whether a bare 64-character hex digest without a filename is permitted.
    pub fn preferred_checksum(&self) -> Option<(&'a ReleaseAsset, bool)> {
        if let Some(asset) = self.per_archive_checksum {
            Some((asset, true))
        } else {
            self.sums_checksum.map(|asset| (asset, false))
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpdateOptions {
    pub no_confirm: bool,
    pub target_version: Option<String>,
    pub check_only: bool,
}

/// Returns the three release binary names (`agent-ooo`, `ooo`, `agent-ooo-mcp`)
/// with `.exe` suffixes when targeting Windows.
pub fn binary_names_for_target(target: &str) -> [&'static str; 3] {
    if is_windows_target(target) {
        WINDOWS_BINARIES
    } else {
        UNIX_BINARIES
    }
}

/// Returns the canonical release archive filename for `target`.
pub fn expected_archive_name(target: &str) -> String {
    if is_windows_target(target) {
        format!("agent-ooo-{target}.zip")
    } else {
        format!("agent-ooo-{target}.tar.gz")
    }
}

fn is_windows_target(target: &str) -> bool {
    target.contains("windows")
}

/// Selects the target archive asset and fail-closed SHA-256 checksum assets from `release`.
pub fn select_release_assets<'a>(
    release: &'a Release,
    target: &str,
) -> anyhow::Result<SelectedAssets<'a>> {
    let expected = expected_archive_name(target);
    let archive = release
        .assets()
        .iter()
        .find(|asset| asset.name() == expected)
        .or_else(|| {
            release.assets().iter().find(|asset| {
                let name = asset.name();
                name.contains(target)
                    && !name.ends_with(".sha256")
                    && (name.ends_with(".tar.gz") || name.ends_with(".zip"))
            })
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Release v{} has no binary archive asset matching target '{}'",
                release.version(),
                target
            )
        })?;

    let per_archive_name = format!("{}.sha256", archive.name());
    let per_archive_checksum = release
        .assets()
        .iter()
        .find(|asset| asset.name() == per_archive_name);
    let sums_checksum = release
        .assets()
        .iter()
        .find(|asset| asset.name() == "SHA256SUMS");

    if per_archive_checksum.is_none() && sums_checksum.is_none() {
        anyhow::bail!(
            "Release v{} has no SHA-256 checksum assets ({} or SHA256SUMS); refusing unverified update",
            release.version(),
            per_archive_name
        );
    }

    Ok(SelectedAssets {
        archive,
        per_archive_checksum,
        sums_checksum,
    })
}

fn is_valid_sha256_hex(candidate: &str) -> bool {
    candidate.len() == SHA256_HEX_LEN && candidate.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_checksum_filename(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_star = trimmed.strip_prefix('*').unwrap_or(trimmed).trim_start();
    without_star.strip_prefix("./").unwrap_or(without_star)
}

/// Parses a SHA-256 digest for `archive_name` from a `.sha256` or `SHA256SUMS` document.
///
/// Accepts GNU coreutils (`<hex>  <name>`, `<hex> *<name>`, `<hex>  ./<name>`),
/// BSD tag (`SHA256 (<name>) = <hex>`), and bare `<hex>` lines when `allow_bare` is `true`.
pub fn parse_sha256_for_archive(
    sums_text: &str,
    archive_name: &str,
    allow_bare: bool,
) -> anyhow::Result<String> {
    for raw_line in sums_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(after_tag) = line.strip_prefix("SHA256") {
            let after_tag = after_tag.trim_start();
            if let Some(inner) = after_tag.strip_prefix('(') {
                if let Some((raw_name, after_paren)) = inner.split_once(')') {
                    if let Some(hex_part) = after_paren.trim_start().strip_prefix('=') {
                        let hex = hex_part.trim();
                        if is_valid_sha256_hex(hex)
                            && normalize_checksum_filename(raw_name) == archive_name
                        {
                            return Ok(hex.to_ascii_lowercase());
                        }
                    }
                }
                continue;
            }
        }

        if let Some(split_idx) = line.find(char::is_whitespace) {
            let (digest_part, rest) = line.split_at(split_idx);
            let name_part = normalize_checksum_filename(rest);
            if is_valid_sha256_hex(digest_part) && name_part == archive_name {
                return Ok(digest_part.to_ascii_lowercase());
            }
        } else if allow_bare && is_valid_sha256_hex(line) {
            return Ok(line.to_ascii_lowercase());
        }
    }

    anyhow::bail!(
        "No valid SHA-256 checksum entry found for '{}'",
        archive_name
    )
}

/// Computes the lowercase SHA-256 hex digest of `path` using a fixed 64 KB stack buffer.
pub fn compute_file_sha256(path: &Path) -> anyhow::Result<String> {
    let mut file = fs::File::open(path)
        .with_context(|| format!("Failed to open {} for SHA-256 hashing", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; HASH_BUFFER_BYTES];

    loop {
        let read_bytes = file.read(&mut buf)?;
        if read_bytes == 0 {
            break;
        }
        hasher.update(&buf[..read_bytes]);
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(SHA256_HEX_LEN);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Verifies `archive_path` against `expected_hex` and any optional API `asset_digest`
/// (`"sha256:<hex>"`). Returns the verified lowercase hex digest.
pub fn verify_archive_sha256(
    archive_path: &Path,
    expected_hex: &str,
    asset_digest: Option<&str>,
) -> anyhow::Result<String> {
    let expected = expected_hex.trim();
    if !is_valid_sha256_hex(expected) {
        anyhow::bail!("Invalid expected SHA-256 digest: '{}'", expected_hex);
    }
    let expected_lower = expected.to_ascii_lowercase();
    let actual_lower = compute_file_sha256(archive_path)?;

    if actual_lower != expected_lower {
        anyhow::bail!(
            "SHA-256 checksum mismatch for {}: expected {}, got {}",
            archive_path.display(),
            expected_lower,
            actual_lower
        );
    }

    if let Some(raw_digest) = asset_digest {
        let Some((algo, digest_hex)) = raw_digest.trim().split_once(':') else {
            anyhow::bail!("Malformed release asset digest '{}'", raw_digest);
        };
        let digest_hex = digest_hex.trim();
        if !algo.eq_ignore_ascii_case("sha256") || !is_valid_sha256_hex(digest_hex) {
            anyhow::bail!(
                "Unsupported or malformed release asset digest '{}'",
                raw_digest
            );
        }
        if !digest_hex.eq_ignore_ascii_case(&actual_lower) {
            anyhow::bail!(
                "Release asset API digest mismatch for {}: expected {}, got {}",
                archive_path.display(),
                digest_hex.to_ascii_lowercase(),
                actual_lower
            );
        }
    }

    Ok(actual_lower)
}

/// Extracts `bin_names` from `archive_path` into `staging_dir`, rejecting symlinks,
/// non-regular files, and zero-byte files, and setting mode `0o755` on Unix.
pub fn extract_binaries_from_archive(
    archive_path: &Path,
    staging_dir: &Path,
    bin_names: &[&str],
) -> anyhow::Result<Vec<(String, PathBuf)>> {
    fs::create_dir_all(staging_dir).with_context(|| {
        format!(
            "Failed to create staging directory {}",
            staging_dir.display()
        )
    })?;

    let extractor = self_update::Extract::from_source(archive_path);
    let mut staged = Vec::with_capacity(bin_names.len());

    for &bin in bin_names {
        extractor.extract_file(staging_dir, bin).with_context(|| {
            format!(
                "Failed to extract '{}' from {}",
                bin,
                archive_path.display()
            )
        })?;

        let extracted_path = staging_dir.join(bin);
        let meta = fs::symlink_metadata(&extracted_path).with_context(|| {
            format!(
                "Extracted binary '{}' missing at {}",
                bin,
                extracted_path.display()
            )
        })?;

        if meta.file_type().is_symlink() {
            anyhow::bail!("Refusing symlinked binary '{}' in archive", bin);
        }
        if !meta.is_file() {
            anyhow::bail!("Extracted entry '{}' is not a regular file", bin);
        }
        if meta.len() == 0 {
            anyhow::bail!("Extracted binary '{}' is empty", bin);
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&extracted_path, fs::Permissions::from_mode(0o755)).with_context(
                || {
                    format!(
                        "Failed to set executable permissions on {}",
                        extracted_path.display()
                    )
                },
            )?;
        }

        staged.push((bin.to_string(), extracted_path));
    }

    Ok(staged)
}

struct AppliedSwap {
    dest: PathBuf,
    stash: Option<PathBuf>,
}

fn rollback_swaps(applied: &[AppliedSwap]) {
    for swap in applied.iter().rev() {
        if fs::symlink_metadata(&swap.dest).is_ok() {
            let _ = fs::remove_file(&swap.dest);
        }
        if let Some(ref stash_path) = swap.stash {
            let _ = fs::rename(stash_path, &swap.dest);
        }
    }
}

fn is_current_exe_dest(dest: &Path, current_exe: &Path) -> bool {
    if dest == current_exe {
        return true;
    }

    if let Ok(canon_current) = fs::canonicalize(current_exe) {
        if let Ok(canon_dest) = fs::canonicalize(dest) {
            return canon_current == canon_dest;
        }
        if let (Some(dest_parent), Some(curr_parent)) = (dest.parent(), canon_current.parent()) {
            if let Ok(canon_dest_parent) = fs::canonicalize(dest_parent) {
                return canon_dest_parent == curr_parent
                    && dest.file_name() == canon_current.file_name();
            }
        }
    }

    false
}

fn swap_single_binary(
    name: &str,
    staged_path: &Path,
    install_dir: &Path,
    stash_dir: &Path,
    applied: &mut Vec<AppliedSwap>,
    updated_paths: &mut Vec<PathBuf>,
) -> anyhow::Result<()> {
    let dest = install_dir.join(name);
    let stash_path = if let Ok(meta) = fs::symlink_metadata(&dest) {
        if meta.is_dir() {
            rollback_swaps(applied);
            anyhow::bail!("Refusing to overwrite directory at {}", dest.display());
        }
        let stash_target = stash_dir.join(name);
        if let Err(err) = fs::rename(&dest, &stash_target) {
            rollback_swaps(applied);
            return Err(err)
                .with_context(|| format!("Failed to stash existing binary at {}", dest.display()));
        }
        Some(stash_target)
    } else {
        None
    };

    if let Err(err) = fs::rename(staged_path, &dest) {
        if let Some(ref stash_target) = stash_path {
            let _ = fs::rename(stash_target, &dest);
        }
        rollback_swaps(applied);
        return Err(err).with_context(|| {
            format!(
                "Failed to install staged binary {} to {}",
                staged_path.display(),
                dest.display()
            )
        });
    }

    applied.push(AppliedSwap {
        dest: dest.clone(),
        stash: stash_path,
    });
    updated_paths.push(dest);
    Ok(())
}

/// Atomically installs all staged binaries into `install_dir` (same filesystem),
/// swapping sibling binaries transactionally before replacing `current_exe`.
/// On any failure, all previously swapped binaries are rolled back.
pub fn install_binaries_atomically(
    staged: &[(String, PathBuf)],
    install_dir: &Path,
    current_exe: &Path,
) -> anyhow::Result<Vec<PathBuf>> {
    if staged.is_empty() {
        anyhow::bail!("No staged binaries provided for installation");
    }

    let stash_dir = tempfile::TempDir::new_in(install_dir).with_context(|| {
        format!(
            "Failed to create rollback stash directory in {}",
            install_dir.display()
        )
    })?;

    let mut siblings = Vec::with_capacity(staged.len());
    let mut self_entries = Vec::new();
    for entry in staged {
        let dest = install_dir.join(&entry.0);
        if is_current_exe_dest(&dest, current_exe) {
            self_entries.push(entry);
        } else {
            siblings.push(entry);
        }
    }

    let mut applied = Vec::with_capacity(staged.len());
    let mut updated_paths = Vec::with_capacity(staged.len());

    for (name, staged_path) in siblings {
        swap_single_binary(
            name,
            staged_path,
            install_dir,
            stash_dir.path(),
            &mut applied,
            &mut updated_paths,
        )?;
    }

    for (name, staged_path) in self_entries {
        #[cfg(windows)]
        {
            let dest = install_dir.join(name);
            if let Err(err) = self_replace::self_replace(staged_path) {
                rollback_swaps(&applied);
                return Err(err).with_context(|| {
                    format!("Failed to replace running executable {}", dest.display())
                });
            }
            updated_paths.push(dest);
        }
        #[cfg(not(windows))]
        {
            swap_single_binary(
                name,
                staged_path,
                install_dir,
                stash_dir.path(),
                &mut applied,
                &mut updated_paths,
            )?;
        }
    }

    Ok(updated_paths)
}

/// Selects either the requested `target_version` (stripping any leading `v`) or
/// the newest release strictly greater than `current_version`.
pub fn select_target_release(
    releases: &[Release],
    current_version: &str,
    target_version: Option<&str>,
) -> anyhow::Result<Option<Release>> {
    if let Some(requested) = target_version {
        let normalized = requested.trim().trim_start_matches('v');
        let matched = releases
            .iter()
            .find(|r| r.version().trim_start_matches('v') == normalized)
            .cloned()
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Release version '{}' not found for {}/{}",
                    requested,
                    REPO_OWNER,
                    REPO_NAME
                )
            })?;
        return Ok(Some(matched));
    }

    let mut best: Option<&Release> = None;
    for release in releases {
        if !self_update::version::bump_is_greater(current_version, release.version())
            .unwrap_or(false)
        {
            continue;
        }
        best = match best {
            None => Some(release),
            Some(existing) => {
                match self_update::version::cmp_versions(release.version(), existing.version()) {
                    Ok(std::cmp::Ordering::Greater) => Some(release),
                    _ => Some(existing),
                }
            }
        };
    }

    Ok(best.cloned())
}

fn resolve_github_token_from_env() -> Option<String> {
    for var in ["GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(val) = env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn download_release_asset(
    url: &str,
    dest_file: fs::File,
    max_bytes: u64,
    show_progress: bool,
) -> anyhow::Result<()> {
    let mut download = self_update::Download::from_url(url);
    download.max_download_size(max_bytes);
    download.show_download_progress(show_progress);
    download.request_header(
        self_update::http::header::ACCEPT,
        "application/octet-stream",
    );
    if url.starts_with("https://api.github.com/") {
        if let Some(token) = resolve_github_token_from_env() {
            download.request_header(
                self_update::http::header::AUTHORIZATION,
                format!("token {}", token),
            );
        }
    }
    download
        .download_to(dest_file)
        .with_context(|| format!("Failed to download release asset from {}", url))?;
    Ok(())
}

fn confirm_update() -> anyhow::Result<bool> {
    print!("Do you want to continue? [Y/n] ");
    std::io::stdout().flush()?;
    let mut input = String::new();
    let bytes = std::io::stdin().lock().read_line(&mut input)?;
    if bytes == 0 {
        return Ok(false);
    }
    let trimmed = input.trim();
    Ok(trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("y")
        || trimmed.eq_ignore_ascii_case("yes"))
}

/// Checks GitHub Releases, verifies SHA-256 checksums, extracts all three
/// Agent OOO binaries (`agent-ooo`, `ooo`, `agent-ooo-mcp`), and swaps them atomically.
pub fn run_update(options: UpdateOptions) -> anyhow::Result<()> {
    let current_version = env!("CARGO_PKG_VERSION");
    println!("{} Checking for updates...", "[UPDATE]".bold().cyan());

    let releases = ReleaseList::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .auth_token_from_env()
        .build()
        .context("Failed to configure GitHub release client")?
        .fetch()
        .context("Failed to fetch releases from GitHub")?
        .into_vec();

    let Some(release) = select_target_release(
        &releases,
        current_version,
        options.target_version.as_deref(),
    )?
    else {
        println!("{} Already up to date (v{})", "★".green(), current_version);
        return Ok(());
    };

    let target = self_update::get_target();
    let selected = select_release_assets(&release, target)?;
    let (checksum_asset, allow_bare) = selected
        .preferred_checksum()
        .context("Missing checksum asset after release validation")?;
    let bin_names = binary_names_for_target(target);

    println!("Target triple: {}", target);
    println!(
        "Release:       v{} -> v{}",
        current_version,
        release.version()
    );
    println!("Archive asset: {}", selected.archive.name());
    println!("Checksum src:  {}", checksum_asset.name());
    println!("Binaries:      {}", bin_names.join(", "));

    if options.check_only {
        println!(
            "{} Check complete (--check enabled; no files downloaded or modified).",
            "★".cyan()
        );
        return Ok(());
    }

    if !options.no_confirm && !confirm_update()? {
        println!("Update aborted.");
        return Ok(());
    }

    let current_exe =
        env::current_exe().context("Failed to resolve current executable path for update")?;
    let install_dir = current_exe.parent().ok_or_else(|| {
        anyhow::anyhow!(
            "Current executable '{}' has no parent install directory",
            current_exe.display()
        )
    })?;

    let work_dir = tempfile::TempDir::new_in(install_dir).with_context(|| {
        format!(
            "Cannot write temporary staging files to install directory {}",
            install_dir.display()
        )
    })?;

    let checksum_path = work_dir.path().join(checksum_asset.name());
    let checksum_file = fs::File::create(&checksum_path)?;
    download_release_asset(
        checksum_asset.download_url(),
        checksum_file,
        MAX_CHECKSUM_BYTES,
        false,
    )?;
    let sums_text = fs::read_to_string(&checksum_path).with_context(|| {
        format!(
            "Failed to read downloaded checksum file {}",
            checksum_path.display()
        )
    })?;
    let expected_hex = parse_sha256_for_archive(&sums_text, selected.archive.name(), allow_bare)?;

    let archive_path = work_dir.path().join(selected.archive.name());
    let archive_file = fs::File::create(&archive_path)?;
    download_release_asset(
        selected.archive.download_url(),
        archive_file,
        MAX_ARCHIVE_BYTES,
        true,
    )?;

    let verified_hex =
        verify_archive_sha256(&archive_path, &expected_hex, selected.archive.digest())?;
    let extract_dir = work_dir.path().join("extracted");
    let staged = extract_binaries_from_archive(&archive_path, &extract_dir, &bin_names)?;
    let updated_paths = install_binaries_atomically(&staged, install_dir, &current_exe)?;

    println!(
        "{} Successfully updated to v{} (SHA-256: {})",
        "★".yellow(),
        release.version(),
        verified_hex
    );
    for path in updated_paths {
        println!("  * {}", path.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    fn build_test_release(version: &str, assets: Vec<ReleaseAsset>) -> Release {
        let mut builder = Release::builder();
        builder.version(version);
        builder.assets(assets);
        builder.build().expect("build test release")
    }

    fn create_tar_gz_fixture(archive_path: &Path, entries: &[(&str, &[u8])]) {
        let file = fs::File::create(archive_path).expect("create tar.gz fixture");
        let encoder = GzEncoder::new(file, Compression::default());
        let mut tar_builder = tar::Builder::new(encoder);

        for &(name, contents) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar_builder
                .append_data(&mut header, name, contents)
                .expect("append tar entry");
        }

        let encoder = tar_builder.into_inner().expect("finish tar");
        encoder.finish().expect("finish gzip");
    }

    fn create_zip_fixture(archive_path: &Path, entries: &[(&str, &[u8])]) {
        let file = fs::File::create(archive_path).expect("create zip fixture");
        let mut zip_writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        for &(name, contents) in entries {
            zip_writer
                .start_file(name, options)
                .expect("start zip entry");
            zip_writer.write_all(contents).expect("write zip entry");
        }

        zip_writer.finish().expect("finish zip");
    }

    #[test]
    fn test_expected_archive_and_binary_names_for_unix_and_windows() {
        assert_eq!(
            expected_archive_name("aarch64-apple-darwin"),
            "agent-ooo-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            expected_archive_name("x86_64-unknown-linux-gnu"),
            "agent-ooo-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            expected_archive_name("aarch64-unknown-linux-gnu"),
            "agent-ooo-aarch64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            expected_archive_name("x86_64-pc-windows-msvc"),
            "agent-ooo-x86_64-pc-windows-msvc.zip"
        );

        assert_eq!(
            binary_names_for_target("x86_64-unknown-linux-gnu"),
            ["agent-ooo", "ooo", "agent-ooo-mcp"]
        );
        assert_eq!(
            binary_names_for_target("x86_64-pc-windows-msvc"),
            ["agent-ooo.exe", "ooo.exe", "agent-ooo-mcp.exe"]
        );
    }

    #[test]
    fn test_select_release_assets_prefers_dot_sha256_falls_back_to_sums_and_fails_closed() {
        let target = "x86_64-unknown-linux-gnu";
        let archive_name = expected_archive_name(target);
        let sha_name = format!("{}.sha256", archive_name);

        // Listed with .sha256 first to confirm `.sha256` is never chosen as the binary archive.
        let release_both = build_test_release(
            "0.6.0",
            vec![
                ReleaseAsset::new(sha_name.clone(), "https://example.test/archive.sha256"),
                ReleaseAsset::new(archive_name.clone(), "https://example.test/archive.tar.gz"),
                ReleaseAsset::new("SHA256SUMS", "https://example.test/SHA256SUMS"),
            ],
        );
        let selected_both =
            select_release_assets(&release_both, target).expect("select with both checksums");
        assert_eq!(selected_both.archive.name(), archive_name);
        let (preferred, allow_bare) = selected_both.preferred_checksum().expect("preferred");
        assert_eq!(preferred.name(), sha_name);
        assert!(allow_bare);

        // Fallback to SHA256SUMS when .sha256 is absent.
        let release_sums_only = build_test_release(
            "0.6.0",
            vec![
                ReleaseAsset::new(archive_name.clone(), "https://example.test/archive.tar.gz"),
                ReleaseAsset::new("SHA256SUMS", "https://example.test/SHA256SUMS"),
            ],
        );
        let selected_sums =
            select_release_assets(&release_sums_only, target).expect("select with SHA256SUMS");
        let (fallback, allow_bare_sums) = selected_sums.preferred_checksum().expect("fallback");
        assert_eq!(fallback.name(), "SHA256SUMS");
        assert!(!allow_bare_sums);

        // Fail closed when neither checksum asset exists.
        let release_no_checksum = build_test_release(
            "0.6.0",
            vec![ReleaseAsset::new(
                archive_name,
                "https://example.test/archive.tar.gz",
            )],
        );
        let err = select_release_assets(&release_no_checksum, target)
            .expect_err("must fail closed without checksums");
        assert!(err.to_string().contains("checksum"));
    }

    #[test]
    fn test_parse_sha256_for_archive_formats_and_rejects_decoys() {
        let archive = "agent-ooo-x86_64-unknown-linux-gnu.tar.gz";
        let valid_upper = "AABBCCDD".repeat(8);
        let valid_lower = valid_upper.to_ascii_lowercase();
        let decoy = "11".repeat(32);

        let gnu_text = format!("# comment\n\n{decoy}  {archive}.extra\n{valid_upper}  {archive}\n");
        assert_eq!(
            parse_sha256_for_archive(&gnu_text, archive, false).expect("parse GNU text"),
            valid_lower
        );

        let gnu_binary = format!("{decoy} *{archive}.sig\n{valid_upper} *{archive}\n");
        assert_eq!(
            parse_sha256_for_archive(&gnu_binary, archive, false).expect("parse GNU binary"),
            valid_lower
        );

        let gnu_dot_slash = format!("{valid_lower}  ./{archive}\n");
        assert_eq!(
            parse_sha256_for_archive(&gnu_dot_slash, archive, false).expect("parse ./ prefix"),
            valid_lower
        );

        let bsd_tag = format!("SHA256 ({archive}) = {valid_upper}\n");
        assert_eq!(
            parse_sha256_for_archive(&bsd_tag, archive, false).expect("parse BSD tag"),
            valid_lower
        );

        assert_eq!(
            parse_sha256_for_archive(&format!("{valid_upper}\n"), archive, true)
                .expect("parse bare hex when allowed"),
            valid_lower
        );
        assert!(
            parse_sha256_for_archive(&format!("{valid_upper}\n"), archive, false).is_err(),
            "bare hex must be rejected when allow_bare is false"
        );
        assert!(
            parse_sha256_for_archive(&format!("{decoy}  {archive}.extra\n"), archive, true)
                .is_err(),
            "decoy prefix filename must be rejected"
        );
    }

    #[test]
    fn test_verify_archive_sha256_accepts_valid_and_rejects_tampered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = dir.path().join("agent-ooo-test.tar.gz");
        fs::write(&archive, b"deterministic archive payload").expect("write archive");

        let digest = compute_file_sha256(&archive).expect("compute sha256");
        let verified = verify_archive_sha256(
            &archive,
            &digest.to_ascii_uppercase(),
            Some(&format!("sha256:{}", digest)),
        )
        .expect("accept matching digest");
        assert_eq!(verified, digest);

        let tampered_expected = if let Some(rest) = digest.strip_prefix('0') {
            format!("f{rest}")
        } else {
            format!("0{}", &digest[1..])
        };
        assert!(verify_archive_sha256(&archive, &tampered_expected, None).is_err());
        assert!(verify_archive_sha256(
            &archive,
            &digest,
            Some(&format!("sha256:{tampered_expected}"))
        )
        .is_err());
        assert!(verify_archive_sha256(&archive, &digest, Some("md5:deadbeef")).is_err());
    }

    #[test]
    fn test_extract_and_atomic_install_tar_gz_all_three_binaries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive_path = dir.path().join("agent-ooo-x86_64-unknown-linux-gnu.tar.gz");
        create_tar_gz_fixture(
            &archive_path,
            &[
                ("agent-ooo", b"new-agent-ooo-bin"),
                ("ooo", b"new-ooo-bin"),
                ("agent-ooo-mcp", b"new-mcp-bin"),
                ("README.md", b"docs"),
            ],
        );

        let install_dir = dir.path().join("bin");
        fs::create_dir_all(&install_dir).expect("create install_dir");
        for bin in UNIX_BINARIES {
            fs::write(install_dir.join(bin), format!("old-{bin}")).expect("seed old binary");
        }

        let staging = tempfile::TempDir::new_in(&install_dir).expect("staging in install_dir");
        let staged = extract_binaries_from_archive(&archive_path, staging.path(), &UNIX_BINARIES)
            .expect("extract all 3 unix binaries");
        assert_eq!(staged.len(), 3);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for (_, path) in &staged {
                let mode = fs::metadata(path).expect("metadata").permissions().mode();
                assert_ne!(mode & 0o111, 0, "extracted binary must be executable");
            }
        }

        // Simulate running from an external path so all 3 use the sibling atomic swap path cleanly.
        let external_exe = dir.path().join("external-runner");
        let updated =
            install_binaries_atomically(&staged, &install_dir, &external_exe).expect("install");
        assert_eq!(updated.len(), 3);
        assert_eq!(
            fs::read(install_dir.join("agent-ooo")).expect("read agent-ooo"),
            b"new-agent-ooo-bin"
        );
        assert_eq!(
            fs::read(install_dir.join("ooo")).expect("read ooo"),
            b"new-ooo-bin"
        );
        assert_eq!(
            fs::read(install_dir.join("agent-ooo-mcp")).expect("read agent-ooo-mcp"),
            b"new-mcp-bin"
        );
    }

    #[test]
    fn test_extract_zip_windows_binaries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive_path = dir.path().join("agent-ooo-x86_64-pc-windows-msvc.zip");
        create_zip_fixture(
            &archive_path,
            &[
                ("agent-ooo.exe", b"mz-agent-ooo"),
                ("ooo.exe", b"mz-ooo"),
                ("agent-ooo-mcp.exe", b"mz-agent-ooo-mcp"),
            ],
        );

        let staging = dir.path().join("staging");
        let staged = extract_binaries_from_archive(&archive_path, &staging, &WINDOWS_BINARIES)
            .expect("extract all 3 windows binaries");
        assert_eq!(staged.len(), 3);
        assert_eq!(
            fs::read(staging.join("agent-ooo.exe")).expect("read agent-ooo.exe"),
            b"mz-agent-ooo"
        );
        assert_eq!(
            fs::read(staging.join("ooo.exe")).expect("read ooo.exe"),
            b"mz-ooo"
        );
        assert_eq!(
            fs::read(staging.join("agent-ooo-mcp.exe")).expect("read agent-ooo-mcp.exe"),
            b"mz-agent-ooo-mcp"
        );
    }

    #[test]
    fn test_atomic_install_rolls_back_all_binaries_on_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        let install_dir = dir.path().join("bin");
        fs::create_dir_all(&install_dir).expect("create install_dir");

        fs::write(install_dir.join("agent-ooo"), b"orig-agent-ooo").expect("seed 1");
        fs::write(install_dir.join("ooo"), b"orig-ooo").expect("seed 2");
        // Simulate a blocking non-empty directory at the 3rd destination.
        let mcp_dir = install_dir.join("agent-ooo-mcp");
        fs::create_dir_all(&mcp_dir).expect("create blocking dir");
        fs::write(mcp_dir.join("keep"), b"keep").expect("seed blocking file");

        let staging = tempfile::TempDir::new_in(&install_dir).expect("staging in install_dir");
        let staged_1 = staging.path().join("agent-ooo");
        let staged_2 = staging.path().join("ooo");
        let staged_3 = staging.path().join("agent-ooo-mcp");
        fs::write(&staged_1, b"new-agent-ooo").expect("stage 1");
        fs::write(&staged_2, b"new-ooo").expect("stage 2");
        fs::write(&staged_3, b"new-mcp").expect("stage 3");

        let staged = vec![
            ("agent-ooo".to_string(), staged_1),
            ("ooo".to_string(), staged_2),
            ("agent-ooo-mcp".to_string(), staged_3),
        ];

        let external_exe = dir.path().join("external-runner");
        let err = install_binaries_atomically(&staged, &install_dir, &external_exe)
            .expect_err("3rd destination directory must fail and roll back");
        assert!(err.to_string().contains("directory"));

        assert_eq!(
            fs::read(install_dir.join("agent-ooo")).expect("read rolled back 1"),
            b"orig-agent-ooo"
        );
        assert_eq!(
            fs::read(install_dir.join("ooo")).expect("read rolled back 2"),
            b"orig-ooo"
        );
        assert!(mcp_dir.is_dir());
        assert_eq!(
            fs::read(mcp_dir.join("keep")).expect("read untouched blocking file"),
            b"keep"
        );
    }
}
