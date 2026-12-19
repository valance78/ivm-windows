//! Static package inspector for `.ipa`, `.app` bundles and ZIP archives with a
//! `.app` bundle. Packages are never executed or extracted to disk.
//!
//! The inspector reads archive structure, `Info.plist` and Mach-O headers.
//! Signature files are detected, but their cryptographic validity is not
//! verified. The inspector never modifies metadata to make a package appear
//! compatible.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use base64::Engine;
use ivm_core::{IvmError, IvmResult, RuntimeKind};
use plist::Value as PlistValue;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;
use zip::ZipArchive;

#[derive(Debug, Clone)]
pub struct PackageLimits {
    pub max_archive_bytes: u64,
    pub max_entries: usize,
    pub max_uncompressed_bytes: u64,
    pub max_plist_bytes: u64,
    pub max_binary_bytes: u64,
    pub max_icon_bytes: u64,
}

impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 4 * 1024 * 1024 * 1024,
            max_entries: 50_000,
            max_uncompressed_bytes: 8 * 1024 * 1024 * 1024,
            max_plist_bytes: 4 * 1024 * 1024,
            max_binary_bytes: 512 * 1024 * 1024,
            max_icon_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageFormat {
    Ipa,
    AppBundle,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    /// iPhoneOS device build (`iphoneos`).
    IosDevice,
    /// iPhone Simulator build (`iphonesimulator`). Required by Remote Xcode.
    IosSimulator,
    MacOs,
    /// Both device and simulator slices/platforms were detected.
    Mixed,
    Unknown,
}

impl TargetPlatform {
    pub fn label(self) -> &'static str {
        match self {
            TargetPlatform::IosDevice => "iphoneos (device build)",
            TargetPlatform::IosSimulator => "iphonesimulator (simulator build)",
            TargetPlatform::MacOs => "macOS",
            TargetPlatform::Mixed => "mixed / conflicting platform metadata",
            TargetPlatform::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachOInfo {
    pub architectures: Vec<String>,
    pub platforms: Vec<String>,
    pub is_64_bit: Option<bool>,
    pub encrypted: Option<bool>,
    pub min_os: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageInfo {
    pub package_path: String,
    pub file_name: String,
    pub format: PackageFormat,
    pub package_size_bytes: u64,
    pub app_name: String,
    pub bundle_id: String,
    pub version: Option<String>,
    pub build_number: Option<String>,
    pub min_os_version: Option<String>,
    pub sdk_name: Option<String>,
    pub target_platform: TargetPlatform,
    pub supported_architectures: Vec<String>,
    pub device_families: Vec<u32>,
    pub signature_status: String,
    pub signature_files_present: bool,
    pub encrypted_binary: Option<bool>,
    pub executable_name: Option<String>,
    pub app_path_in_package: String,
    pub icon_png_base64: Option<String>,
    pub warnings: Vec<String>,
    pub analyzed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityReport {
    pub runtime: RuntimeKind,
    pub compatible: bool,
    pub reasons: Vec<String>,
    pub recommendations: Vec<String>,
}

/// Inspects a package with default safety limits.
pub fn inspect(package_path: &Path) -> IvmResult<PackageInfo> {
    inspect_with_limits(package_path, &PackageLimits::default())
}

pub fn inspect_with_limits(package_path: &Path, limits: &PackageLimits) -> IvmResult<PackageInfo> {
    if !package_path.exists() {
        return Err(IvmError::Package(format!(
            "package not found: {}",
            package_path.display()
        )));
    }
    if package_path.is_dir() {
        if package_path.extension().and_then(|e| e.to_str()) != Some("app") {
            return Err(IvmError::Package(
                "directory packages must have the .app extension".into(),
            ));
        }
        inspect_app_dir(package_path, limits)
    } else {
        inspect_file(package_path, limits)
    }
}

/// Checks whether a package can run on a runtime. This is intentionally strict:
/// `iphoneos` and `iphonesimulator` builds are different targets even when both
/// use ARM64.
pub fn check_compatibility(info: &PackageInfo, runtime: RuntimeKind) -> CompatibilityReport {
    let mut reasons = Vec::new();
    let mut recommendations = Vec::new();
    let mut compatible = true;

    match runtime {
        RuntimeKind::RemoteXcode => {
            if info.target_platform != TargetPlatform::IosSimulator {
                compatible = false;
                reasons.push(format!(
                    "Package target is {}, but Remote Xcode Simulator needs an iphonesimulator build. An iPhoneOS device build is not compatible, even on ARM64.",
                    info.target_platform.label()
                ));
                recommendations.push(
                    "Rebuild the app from source in Xcode with a Simulator destination, then install the resulting .app or simulator package.".into(),
                );
            }
            if info.supported_architectures.iter().all(|a| a == "arm64") {
                // arm64 simulator builds exist (Apple Silicon); no issue.
            }
        }
        RuntimeKind::LegacyHle => {
            if info.target_platform != TargetPlatform::IosDevice {
                compatible = false;
                reasons.push(format!(
                    "touchHLE executes early iPhoneOS device binaries, not {} packages.",
                    info.target_platform.label()
                ));
            }
            let has_32bit_arm = info
                .supported_architectures
                .iter()
                .any(|a| a == "armv6" || a == "armv7" || a == "armv7s");
            if !has_32bit_arm {
                compatible = false;
                reasons.push(
                    "touchHLE supports 32-bit ARM (armv6/armv7) binaries only. 64-bit iOS is never supported by touchHLE.".into(),
                );
            }
            match parse_major(&info.min_os_version) {
                Some(major) if major <= 4 => {}
                Some(major) => {
                    compatible = false;
                    reasons.push(format!(
                        "Minimum OS version {} is newer than iOS 4.0.x; touchHLE does not support it.",
                        info.min_os_version.as_deref().unwrap_or("?")
                    ));
                }
                None => {
                    compatible = false;
                    reasons.push(
                        "Minimum OS version is missing, so touchHLE compatibility cannot be confirmed."
                            .into(),
                    );
                }
            }
            if info.encrypted_binary == Some(true) {
                compatible = false;
                reasons.push(
                    "The executable appears to be App Store encrypted (cryptid != 0). touchHLE needs a decrypted binary; iVM does not decrypt apps.".into(),
                );
            }
            if compatible {
                recommendations.push(
                    "Only a small set of early apps works in touchHLE. Check appdb.touchhle.org and use software you obtained legally.".into(),
                );
            }
        }
        RuntimeKind::PhysicalDevice => {
            compatible = false;
            reasons.push(
                "Physical-device deployment is not implemented in iVM. A separate authorized Apple toolchain is required."
                    .into(),
            );
            if info.target_platform != TargetPlatform::IosDevice {
                reasons.push(format!(
                    "This package is {}; physical devices need an iphoneos build.",
                    info.target_platform.label()
                ));
            } else if !info.signature_files_present {
                reasons.push(
                    "No signature metadata was found. A correctly signed development build is required for a physical device."
                        .into(),
                );
            }
        }
        RuntimeKind::LocalCompatibility => {
            compatible = false;
            reasons.push(
                "The Local Compatibility Runtime is not implemented. There is no local iOS execution engine in iVM."
                    .into(),
            );
        }
    }

    CompatibilityReport {
        runtime,
        compatible,
        reasons,
        recommendations,
    }
}

fn parse_major(version: &Option<String>) -> Option<u32> {
    version
        .as_deref()?
        .split('.')
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
}

// ---------------------------------------------------------------------------
// Archive inspection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ZipEntryMeta {
    index: usize,
    name: String,
    size: u64,
}

fn validate_entry_name(name: &str) -> IvmResult<()> {
    if name.contains('\0') {
        return Err(IvmError::Package("archive entry contains NUL byte".into()));
    }
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(IvmError::Package(format!(
            "archive entry uses an absolute path: {name}"
        )));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(IvmError::Package(format!(
            "archive entry uses a drive path: {name}"
        )));
    }
    for component in normalized.split('/') {
        if component == ".." || component == "." {
            return Err(IvmError::Package(format!(
                "archive entry escapes the package root: {name}"
            )));
        }
    }
    Ok(())
}

fn inspect_file(package_path: &Path, limits: &PackageLimits) -> IvmResult<PackageInfo> {
    let metadata = fs::metadata(package_path)?;
    if metadata.len() > limits.max_archive_bytes {
        return Err(IvmError::Package(format!(
            "package size {} exceeds the {} byte limit",
            metadata.len(),
            limits.max_archive_bytes
        )));
    }
    let ext = package_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = match ext.as_str() {
        "ipa" => PackageFormat::Ipa,
        "zip" => PackageFormat::Zip,
        other => {
            return Err(IvmError::Package(format!(
                "unsupported package extension '.{other}'; expected .ipa, .zip or a .app directory"
            )))
        }
    };

    let file = File::open(package_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| IvmError::Package(format!("invalid ZIP archive: {e}")))?;
    if archive.len() > limits.max_entries {
        return Err(IvmError::Package(format!(
            "archive has {} entries, limit is {}",
            archive.len(),
            limits.max_entries
        )));
    }

    let mut entries = Vec::with_capacity(archive.len());
    let mut total_uncompressed: u64 = 0;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|e| IvmError::Package(format!("cannot read archive entry {index}: {e}")))?;
        let name = entry.name().to_string();
        validate_entry_name(&name)?;
        let size = entry.size();
        total_uncompressed = total_uncompressed
            .checked_add(size)
            .ok_or_else(|| IvmError::Package("archive size overflow".into()))?;
        if total_uncompressed > limits.max_uncompressed_bytes {
            return Err(IvmError::Package(format!(
                "uncompressed archive size exceeds the {} byte limit",
                limits.max_uncompressed_bytes
            )));
        }
        entries.push(ZipEntryMeta { index, name, size });
    }

    let (app_prefix, plist_meta) = locate_plist_in_archive(&entries)?;
    let plist_bytes = read_zip_entry(&mut archive, plist_meta, limits.max_plist_bytes)?;
    let plist = parse_info_plist(&plist_bytes)?;

    let exe_name = plist
        .get("CFBundleExecutable")
        .and_then(|v| v.as_string())
        .map(str::to_owned);
    let warnings = Vec::new();
    let mut info = PackageInfo {
        package_path: package_path.to_string_lossy().into_owned(),
        file_name: file_name_of(package_path),
        format,
        package_size_bytes: metadata.len(),
        app_name: plist_app_name(&plist, &app_prefix),
        bundle_id: plist_string(&plist, "CFBundleIdentifier").unwrap_or_default(),
        version: plist_string(&plist, "CFBundleShortVersionString"),
        build_number: plist_string(&plist, "CFBundleVersion"),
        min_os_version: plist_string(&plist, "MinimumOSVersion"),
        sdk_name: plist_string(&plist, "DTSDKName"),
        target_platform: TargetPlatform::Unknown,
        supported_architectures: Vec::new(),
        device_families: plist_int_array(&plist, "UIDeviceFamily"),
        signature_status: String::new(),
        signature_files_present: false,
        encrypted_binary: None,
        executable_name: exe_name.clone(),
        app_path_in_package: app_prefix.clone(),
        icon_png_base64: None,
        warnings,
        analyzed_at: ivm_core::device::now_rfc3339(),
    };

    if info.bundle_id.trim().is_empty() {
        return Err(IvmError::Package(
            "Info.plist has no CFBundleIdentifier".into(),
        ));
    }

    if let Some(exe_name) = exe_name {
        let exe_entry_name = format!("{app_prefix}/{exe_name}");
        if let Some(meta) = entries.iter().find(|e| e.name == exe_entry_name) {
            if meta.size <= limits.max_binary_bytes {
                let bytes = read_zip_entry(&mut archive, meta, limits.max_binary_bytes)?;
                apply_macho(&mut info, &bytes);
            } else {
                info.warnings.push(format!(
                    "executable is larger than the {} byte inspection limit",
                    limits.max_binary_bytes
                ));
            }
        } else {
            info.warnings
                .push(format!("executable '{exe_entry_name}' was not found in the archive"));
        }
    } else {
        info.warnings
            .push("Info.plist has no CFBundleExecutable".into());
    }

    let sig_prefix = format!("{app_prefix}/_CodeSignature/CodeResources");
    let provision = format!("{app_prefix}/embedded.mobileprovision");
    let has_sig_files = entries
        .iter()
        .any(|e| e.name == sig_prefix || e.name.starts_with(&format!("{app_prefix}/_CodeSignature/")));
    let has_provision = entries.iter().any(|e| e.name == provision);
    set_signature_status(&mut info, has_sig_files, has_provision);

    if let Some(meta) = find_best_icon_in_archive(&entries, &app_prefix, limits) {
        if meta.size <= limits.max_icon_bytes {
            let bytes = read_zip_entry(&mut archive, meta, limits.max_icon_bytes)?;
            if png_dimensions(&bytes).is_some() {
                info.icon_png_base64 =
                    Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
            }
        }
    }

    finalize_platform(&plist, &mut info);
    Ok(info)
}

fn locate_plist_in_archive(entries: &[ZipEntryMeta]) -> IvmResult<(String, &ZipEntryMeta)> {
    let mut candidates: Vec<(String, &ZipEntryMeta)> = Vec::new();
    for entry in entries {
        let parts: Vec<&str> = entry.name.split('/').collect();
        let app_dir = if parts.len() == 3 && parts[0] == "Payload" && parts[1].ends_with(".app") {
            Some(format!("Payload/{}", parts[1]))
        } else if parts.len() == 2 && parts[0].ends_with(".app") {
            Some(parts[0].to_string())
        } else {
            None
        };
        if let Some(app_dir) = app_dir {
            if parts.last() == Some(&"Info.plist") {
                candidates.push((app_dir, entry));
            }
        }
    }
    if candidates.is_empty() {
        return Err(IvmError::Package(
            "no main .app/Info.plist found. An IPA must contain Payload/<App>.app/Info.plist."
                .into(),
        ));
    }
    // Prefer a top-level app over nested helper apps, then shortest name.
    candidates.sort_by(|a, b| {
        a.0.matches('/').count().cmp(&b.0.matches('/').count()).then(a.0.cmp(&b.0))
    });
    Ok(candidates.remove(0))
}

fn read_zip_entry(
    archive: &mut ZipArchive<File>,
    meta: &ZipEntryMeta,
    limit: u64,
) -> IvmResult<Vec<u8>> {
    if meta.size > limit {
        return Err(IvmError::Package(format!(
            "entry '{}' is {} bytes, inspection limit is {} bytes",
            meta.name, meta.size, limit
        )));
    }
    let entry = archive
        .by_index(meta.index)
        .map_err(|e| IvmError::Package(format!("cannot open '{}': {e}", meta.name)))?;
    let mut bytes = Vec::new();
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| IvmError::Package(format!("cannot read '{}': {e}", meta.name)))?;
    if bytes.len() as u64 > limit {
        return Err(IvmError::Package(format!(
            "entry '{}' exceeds the inspection limit",
            meta.name
        )));
    }
    Ok(bytes)
}

fn find_best_icon_in_archive<'a>(
    entries: &'a [ZipEntryMeta],
    app_prefix: &str,
    limits: &PackageLimits,
) -> Option<&'a ZipEntryMeta> {
    let prefix = format!("{app_prefix}/");
    let mut best: Option<(u64, &ZipEntryMeta)> = None;
    for entry in entries {
        if !entry.name.starts_with(&prefix) || !entry.name.to_ascii_lowercase().ends_with(".png") {
            continue;
        }
        let relative = &entry.name[prefix.len()..];
        if relative.contains('/') {
            continue;
        }
        let base = relative.to_ascii_lowercase();
        if !(base.starts_with("appicon") || base.starts_with("itunesartwork")) {
            continue;
        }
        if entry.size > limits.max_icon_bytes {
            continue;
        }
        if best.map(|(size, _)| entry.size > size).unwrap_or(true) {
            best = Some((entry.size, entry));
        }
    }
    best.map(|(_, entry)| entry)
}

// ---------------------------------------------------------------------------
// .app directory inspection
// ---------------------------------------------------------------------------

fn inspect_app_dir(package_path: &Path, limits: &PackageLimits) -> IvmResult<PackageInfo> {
    let plist_path = package_path.join("Info.plist");
    if !plist_path.is_file() {
        return Err(IvmError::Package(
            "the .app bundle has no Info.plist".into(),
        ));
    }
    let plist_bytes = read_file_limited(&plist_path, limits.max_plist_bytes)?;
    let plist = parse_info_plist(&plist_bytes)?;
    let bundle_id = plist_string(&plist, "CFBundleIdentifier").unwrap_or_default();
    if bundle_id.trim().is_empty() {
        return Err(IvmError::Package(
            "Info.plist has no CFBundleIdentifier".into(),
        ));
    }
    let mut total_size: u64 = 0;
    let mut file_count = 0usize;
    for entry in WalkDir::new(package_path).follow_links(false).max_depth(12) {
        let entry = entry.map_err(|e| IvmError::Package(format!("cannot walk .app bundle: {e}")))?;
        if entry.path_is_symlink() {
            return Err(IvmError::Package(format!(
                "symbolic links are not allowed in .app bundles: {}",
                entry.path().display()
            )));
        }
        if entry.file_type().is_file() {
            file_count += 1;
            total_size = total_size
                .checked_add(entry.metadata().map(|m| m.len()).unwrap_or(0))
                .ok_or_else(|| IvmError::Package("bundle size overflow".into()))?;
        }
    }
    if file_count > limits.max_entries {
        return Err(IvmError::Package(format!(
            "bundle has {file_count} files, limit is {}",
            limits.max_entries
        )));
    }
    if total_size > limits.max_uncompressed_bytes {
        return Err(IvmError::Package(
            "bundle size exceeds the inspection limit".into(),
        ));
    }

    let exe_name = plist_string(&plist, "CFBundleExecutable");
    let folder_name = package_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "App.app".into());
    let mut info = PackageInfo {
        package_path: package_path.to_string_lossy().into_owned(),
        file_name: folder_name.clone(),
        format: PackageFormat::AppBundle,
        package_size_bytes: total_size,
        app_name: plist_app_name(&plist, &folder_name),
        bundle_id,
        version: plist_string(&plist, "CFBundleShortVersionString"),
        build_number: plist_string(&plist, "CFBundleVersion"),
        min_os_version: plist_string(&plist, "MinimumOSVersion"),
        sdk_name: plist_string(&plist, "DTSDKName"),
        target_platform: TargetPlatform::Unknown,
        supported_architectures: Vec::new(),
        device_families: plist_int_array(&plist, "UIDeviceFamily"),
        signature_status: String::new(),
        signature_files_present: false,
        encrypted_binary: None,
        executable_name: exe_name.clone(),
        app_path_in_package: folder_name,
        icon_png_base64: None,
        warnings: Vec::new(),
        analyzed_at: ivm_core::device::now_rfc3339(),
    };

    if let Some(exe_name) = exe_name {
        let exe_path = package_path.join(&exe_name);
        if exe_path.is_file() {
            match read_file_limited(&exe_path, limits.max_binary_bytes) {
                Ok(bytes) => apply_macho(&mut info, &bytes),
                Err(error) => info.warnings.push(format!("cannot inspect executable: {error}")),
            }
        } else {
            info.warnings
                .push(format!("executable '{exe_name}' was not found in the bundle"));
        }
    }

    let code_signature = package_path.join("_CodeSignature");
    let has_sig_files = code_signature.is_dir()
        && fs::read_dir(&code_signature)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
    let has_provision = package_path.join("embedded.mobileprovision").is_file();
    set_signature_status(&mut info, has_sig_files, has_provision);

    // Find the largest top-level AppIcon*.png / iTunesArtwork*.png.
    let mut best_icon: Option<(u64, PathBuf)> = None;
    if let Ok(read_dir) = fs::read_dir(package_path) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.ends_with(".png")
                || !(name.starts_with("appicon") || name.starts_with("itunesartwork"))
            {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if size <= limits.max_icon_bytes
                && best_icon.as_ref().map(|(s, _)| size > *s).unwrap_or(true)
            {
                best_icon = Some((size, path));
            }
        }
    }
    if let Some((_, icon_path)) = best_icon {
        if let Ok(bytes) = read_file_limited(&icon_path, limits.max_icon_bytes) {
            if png_dimensions(&bytes).is_some() {
                info.icon_png_base64 =
                    Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
            }
        }
    }

    finalize_platform(&plist, &mut info);
    Ok(info)
}

fn read_file_limited(path: &Path, limit: u64) -> IvmResult<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > limit {
        return Err(IvmError::Package(format!(
            "file '{}' exceeds the {} byte inspection limit",
            path.display(),
            limit
        )));
    }
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(IvmError::Package(format!(
            "file '{}' exceeds the inspection limit",
            path.display()
        )));
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Info.plist helpers
// ---------------------------------------------------------------------------

fn parse_info_plist(bytes: &[u8]) -> IvmResult<plist::Dictionary> {
    let value = PlistValue::from_reader(Cursor::new(bytes))
        .map_err(|e| IvmError::Package(format!("cannot parse Info.plist: {e}")))?;
    match value {
        PlistValue::Dictionary(dict) => Ok(dict),
        _ => Err(IvmError::Package(
            "Info.plist root must be a dictionary".into(),
        )),
    }
}

fn plist_string(dict: &plist::Dictionary, key: &str) -> Option<String> {
    dict.get(key)
        .and_then(|v| v.as_string())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn plist_int_array(dict: &plist::Dictionary, key: &str) -> Vec<u32> {
    dict.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_unsigned_integer().map(|n| n as u32))
                .collect()
        })
        .unwrap_or_default()
}

fn plist_app_name(dict: &plist::Dictionary, app_prefix: &str) -> String {
    plist_string(dict, "CFBundleDisplayName")
        .or_else(|| plist_string(dict, "CFBundleName"))
        .unwrap_or_else(|| {
            app_prefix
                .rsplit('/')
                .next()
                .unwrap_or("App")
                .trim_end_matches(".app")
                .to_string()
        })
}

fn set_signature_status(info: &mut PackageInfo, has_sig_files: bool, has_provision: bool) {
    info.signature_files_present = has_sig_files || has_provision;
    info.signature_status = match (has_sig_files, has_provision) {
        (true, true) => {
            "Signature files present (_CodeSignature + embedded.mobileprovision); cryptographic validity not verified by iVM".into()
        }
        (true, false) => {
            "Signature files present (_CodeSignature); cryptographic validity not verified by iVM".into()
        }
        (false, true) => {
            "Provisioning profile present; no _CodeSignature directory found; validity not verified".into()
        }
        (false, false) => {
            "No signature metadata found (not signed, or signature files are not part of this package)".into()
        }
    };
}

fn finalize_platform(plist: &plist::Dictionary, info: &mut PackageInfo) {
    let plist_platform = platform_from_plist(plist);
    if info.target_platform == TargetPlatform::Unknown {
        info.target_platform = plist_platform;
    }
    // If Info.plist and Mach-O disagree, never silently pick the convenient one.
    if plist_platform != TargetPlatform::Unknown
        && info.target_platform != TargetPlatform::Unknown
        && plist_platform != info.target_platform
    {
        info.warnings.push(format!(
            "Info.plist platform ({}) differs from Mach-O platform ({})",
            plist_platform.label(),
            info.target_platform.label()
        ));
    }
    if info.target_platform == TargetPlatform::Unknown {
        info.warnings.push(
            "Build target platform could not be determined from Info.plist or Mach-O load commands."
                .into(),
        );
    }
    if info.target_platform == TargetPlatform::IosDevice
        && plist_platform == TargetPlatform::IosSimulator
    {
        info.warnings.push(
            "Info.plist says iphonesimulator but the executable was linked for iphoneos. Treating the binary linkage as authoritative."
                .into(),
        );
    }
}

fn platform_from_plist(plist: &plist::Dictionary) -> TargetPlatform {
    let supported: Vec<String> = plist
        .get("CFBundleSupportedPlatforms")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_string().map(|s| s.to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();
    let dt_platform = plist_string(plist, "DTPlatformName").unwrap_or_default().to_ascii_lowercase();
    let sdk = plist_string(plist, "DTSDKName").unwrap_or_default().to_ascii_lowercase();
    let sim = supported.iter().any(|s| s == "iphonesimulator")
        || dt_platform == "iphonesimulator"
        || sdk.starts_with("iphonesimulator");
    let dev = supported.iter().any(|s| s == "iphoneos")
        || dt_platform == "iphoneos"
        || (sdk.starts_with("iphoneos") && !sim);
    let mac = supported.iter().any(|s| s == "macosx") || dt_platform == "macosx";
    match (sim, dev) {
        (true, true) => TargetPlatform::Mixed,
        (true, false) => TargetPlatform::IosSimulator,
        (false, true) => TargetPlatform::IosDevice,
        (false, false) if mac => TargetPlatform::MacOs,
        _ => TargetPlatform::Unknown,
    }
}

fn apply_macho(info: &mut PackageInfo, bytes: &[u8]) {
    match parse_macho(bytes) {
        Ok(macho) => {
            info.supported_architectures = macho.architectures.clone();
            info.encrypted_binary = macho.encrypted;
            if let Some(min_os) = macho.min_os.as_ref() {
                if info.min_os_version.is_none() {
                    info.min_os_version = Some(min_os.clone());
                }
            }
            let has_sim = macho.platforms.iter().any(|p| p == "iossimulator")
                || macho.platforms.iter().any(|p| p == "tvos_simulator")
                || macho.platforms.iter().any(|p| p == "watchos_simulator");
            let has_device = macho.platforms.iter().any(|p| p == "ios")
                || macho.platforms.iter().any(|p| p == "tvos")
                || macho.platforms.iter().any(|p| p == "watchos");
            let has_mac = macho.platforms.iter().any(|p| p == "macos");
            info.target_platform = match (has_sim, has_device) {
                (true, true) => TargetPlatform::Mixed,
                (true, false) => TargetPlatform::IosSimulator,
                (false, true) => TargetPlatform::IosDevice,
                (false, false) if has_mac => TargetPlatform::MacOs,
                _ => TargetPlatform::Unknown,
            };
            if macho.platforms.is_empty() && !macho.architectures.is_empty() {
                // Older binaries use LC_VERSION_MIN_* which parse_macho maps
                // to a coarse platform when available.
            }
        }
        Err(error) => info
            .warnings
            .push(format!("executable is not a recognized Mach-O binary: {error}")),
    }
}

// ---------------------------------------------------------------------------
// Mach-O parser
// ---------------------------------------------------------------------------

const MH_MAGIC: u32 = 0xfeed_face;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;

const LC_BUILD_VERSION: u32 = 0x32;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_ENCRYPTION_INFO: u32 = 0x21;
const LC_ENCRYPTION_INFO_64: u32 = 0x2c;

/// Parses a thin or universal Mach-O header. Reads only header metadata.
pub fn parse_macho(bytes: &[u8]) -> IvmResult<MachOInfo> {
    if bytes.len() < 4 {
        return Err(IvmError::Package("file is too small for Mach-O".into()));
    }
    let be_magic = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if be_magic == FAT_MAGIC || be_magic == FAT_MAGIC_64 {
        return parse_fat(bytes, be_magic == FAT_MAGIC_64);
    }
    parse_thin(bytes)
}

fn read_u32(bytes: &[u8], offset: usize, big_endian: bool) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    let arr = [slice[0], slice[1], slice[2], slice[3]];
    Some(if big_endian {
        u32::from_be_bytes(arr)
    } else {
        u32::from_le_bytes(arr)
    })
}

fn parse_fat(bytes: &[u8], is_64: bool) -> IvmResult<MachOInfo> {
    let count = read_u32(bytes, 4, true)
        .ok_or_else(|| IvmError::Package("truncated FAT header".into()))? as usize;
    if count == 0 || count > 64 {
        return Err(IvmError::Package(format!(
            "unreasonable FAT architecture count: {count}"
        )));
    }
    let entry_size = if is_64 { 32 } else { 20 };
    let mut architectures = BTreeSet::new();
    let mut platforms = BTreeSet::new();
    let mut encrypted: Option<bool> = None;
    let mut min_os: Option<String> = None;
    let mut is_64_bit: Option<bool> = None;
    let mut parsed_any = false;
    for i in 0..count {
        let base = 8 + i * entry_size;
        let cputype = read_u32(bytes, base, true)
            .ok_or_else(|| IvmError::Package("truncated FAT arch entry".into()))?;
        let (offset, size) = if is_64 {
            let off = bytes
                .get(base + 8..base + 16)
                .map(|s| u64::from_be_bytes(s.try_into().unwrap()) as usize);
            let sz = bytes
                .get(base + 16..base + 24)
                .map(|s| u64::from_be_bytes(s.try_into().unwrap()) as usize);
            (off, sz)
        } else {
            (
                read_u32(bytes, base + 8, true).map(|v| v as usize),
                read_u32(bytes, base + 12, true).map(|v| v as usize),
            )
        };
        let subtype = read_u32(bytes, base + 4, true).unwrap_or(0);
        architectures.insert(cpu_name(cputype, subtype));
        if let (Some(offset), Some(size)) = (offset, size) {
            if let Some(slice) = bytes.get(offset..offset.saturating_add(size)) {
                if let Ok(thin) = parse_thin(slice) {
                    parsed_any = true;
                    platforms.extend(thin.platforms);
                    if thin.encrypted == Some(true) {
                        encrypted = Some(true);
                    } else if encrypted.is_none() && thin.encrypted.is_some() {
                        encrypted = thin.encrypted;
                    }
                    if min_os.is_none() {
                        min_os = thin.min_os;
                    }
                    is_64_bit = match (is_64_bit, thin.is_64_bit) {
                        (Some(a), Some(b)) => Some(a && b),
                        (None, b) => b,
                        (a, None) => a,
                    };
                }
            }
        }
    }
    if !parsed_any {
        // The container is still recognizable; keep architecture names.
    }
    Ok(MachOInfo {
        architectures: architectures.into_iter().collect(),
        platforms: platforms.into_iter().collect(),
        is_64_bit,
        encrypted,
        min_os,
    })
}

fn parse_thin(bytes: &[u8]) -> IvmResult<MachOInfo> {
    if bytes.len() < 28 {
        return Err(IvmError::Package("truncated Mach-O header".into()));
    }
    let le_magic = read_u32(bytes, 0, false).unwrap_or(0);
    let (big_endian, is_64) = if le_magic == MH_MAGIC {
        (false, false)
    } else if le_magic == MH_MAGIC_64 {
        (false, true)
    } else {
        let be_magic = read_u32(bytes, 0, true).unwrap_or(0);
        if be_magic == MH_MAGIC {
            (true, false)
        } else if be_magic == MH_MAGIC_64 {
            (true, true)
        } else {
            return Err(IvmError::Package(format!(
                "unrecognized Mach-O magic 0x{le_magic:08x}"
            )));
        }
    };
    let header_size = if is_64 { 32 } else { 28 };
    if bytes.len() < header_size {
        return Err(IvmError::Package("truncated Mach-O header".into()));
    }
    let cputype = read_u32(bytes, 4, big_endian).unwrap_or(0);
    let cpusubtype = read_u32(bytes, 8, big_endian).unwrap_or(0);
    let ncmds = read_u32(bytes, 16, big_endian).unwrap_or(0) as usize;
    if ncmds > 100_000 {
        return Err(IvmError::Package("unreasonable Mach-O load command count".into()));
    }
    let mut platforms = BTreeSet::new();
    let mut encrypted: Option<bool> = None;
    let mut min_os: Option<String> = None;
    let mut offset = header_size;
    for _ in 0..ncmds {
        let cmd = match read_u32(bytes, offset, big_endian) {
            Some(v) => v,
            None => break,
        };
        let cmdsize = match read_u32(bytes, offset + 4, big_endian) {
            Some(v) if v >= 8 => v as usize,
            _ => break,
        };
        let cmd_end = match offset.checked_add(cmdsize) {
            Some(end) if end <= bytes.len() => end,
            _ => break,
        };
        match cmd {
            LC_BUILD_VERSION => {
                if cmdsize >= 24 {
                    let platform = read_u32(bytes, offset + 8, big_endian).unwrap_or(0);
                    platforms.insert(platform_name(platform).to_string());
                    let minos = read_u32(bytes, offset + 12, big_endian).unwrap_or(0);
                    if min_os.is_none() {
                        min_os = Some(decode_version(minos));
                    }
                }
            }
            LC_VERSION_MIN_IPHONEOS => {
                platforms.insert("ios".into());
                if cmdsize >= 16 && min_os.is_none() {
                    let version = read_u32(bytes, offset + 8, big_endian).unwrap_or(0);
                    min_os = Some(decode_version(version));
                }
            }
            LC_ENCRYPTION_INFO | LC_ENCRYPTION_INFO_64 => {
                if cmdsize >= 20 {
                    let cryptid = read_u32(bytes, offset + 16, big_endian).unwrap_or(0);
                    if cryptid != 0 {
                        encrypted = Some(true);
                    } else if encrypted.is_none() {
                        encrypted = Some(false);
                    }
                }
            }
            _ => {}
        }
        offset = cmd_end;
    }
    Ok(MachOInfo {
        architectures: vec![cpu_name(cputype, cpusubtype)],
        platforms: platforms.into_iter().collect(),
        is_64_bit: Some(is_64),
        encrypted,
        min_os,
    })
}

fn cpu_name(cputype: u32, cpusubtype: u32) -> String {
    // CPU_SUBTYPE_MASK is the high byte; the low 24 bits hold the subtype.
    let subtype = cpusubtype & 0x00ff_ffff;
    match cputype {
        // CPU_TYPE_ARM. armv6/armv7/armv7s share the CPU type and differ by subtype.
        12 => match subtype {
            6 => "armv6".into(),
            9 => "armv7".into(),
            11 => "armv7s".into(),
            _ => "arm".into(),
        },
        0x0100_000c => "arm64".into(),
        0x0200_000c => "arm64_32".into(),
        7 => "x86".into(),
        0x0100_0007 => "x86_64".into(),
        other => format!("cpu_0x{other:08x}"),
    }
}

fn platform_name(platform: u32) -> &'static str {
    match platform {
        1 => "macos",
        2 => "ios",
        3 => "tvos",
        4 => "watchos",
        5 => "bridgeos",
        6 => "maccatalyst",
        7 => "iossimulator",
        8 => "tvos_simulator",
        9 => "watchos_simulator",
        10 => "driverkit",
        11 => "visionos",
        12 => "visionos_simulator",
        _ => "unknown",
    }
}

fn decode_version(value: u32) -> String {
    let major = value >> 16;
    let minor = (value >> 8) & 0xff;
    let patch = value & 0xff;
    format!("{major}.{minor}.{patch}")
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "package".into())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    fn minimal_macho(platform: u32, cputype: u32, is_64: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        let magic: u32 = if is_64 { MH_MAGIC_64 } else { MH_MAGIC };
        bytes.extend_from_slice(&magic.to_le_bytes());
        bytes.extend_from_slice(&cputype.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes()); // cpusubtype
        bytes.extend_from_slice(&2u32.to_le_bytes()); // MH_EXECUTE
        bytes.extend_from_slice(&1u32.to_le_bytes()); // ncmds
        bytes.extend_from_slice(&24u32.to_le_bytes()); // sizeofcmds
        bytes.extend_from_slice(&0u32.to_le_bytes()); // flags
        if is_64 {
            bytes.extend_from_slice(&0u32.to_le_bytes()); // reserved
        }
        // LC_BUILD_VERSION
        bytes.extend_from_slice(&LC_BUILD_VERSION.to_le_bytes());
        bytes.extend_from_slice(&24u32.to_le_bytes());
        bytes.extend_from_slice(&platform.to_le_bytes());
        bytes.extend_from_slice(&((15u32 << 16) | (0 << 8)).to_le_bytes()); // minos 15.0
        bytes.extend_from_slice(&((27u32 << 16) | (0 << 8)).to_le_bytes()); // sdk 27.0
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes
    }

    fn plist_xml(platform: &str, executable: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDisplayName</key><string>Demo App</string>
<key>CFBundleIdentifier</key><string>com.example.demo</string>
<key>CFBundleName</key><string>Demo</string>
<key>CFBundleShortVersionString</key><string>1.2.3</string>
<key>CFBundleVersion</key><string>42</string>
<key>CFBundleExecutable</key><string>{executable}</string>
<key>MinimumOSVersion</key><string>15.0</string>
<key>DTPlatformName</key><string>{platform}</string>
<key>DTSDKName</key><string>{platform}27.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>{}</string></array>
<key>UIDeviceFamily</key><array><integer>1</integer></array>
</dict></plist>"#,
            if platform == "iphonesimulator" { "iPhoneSimulator" } else { "iPhoneOS" }
        )
    }

    fn build_ipa(dir: &Path, name: &str, platform: &str, macho_platform: u32, cputype: u32, is_64: bool) -> PathBuf {
        let path = dir.join(name);
        let file = File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let app = format!("Payload/Demo.app");
        zip.start_file(format!("{app}/Info.plist"), options).unwrap();
        zip.write_all(plist_xml(platform, "Demo").as_bytes()).unwrap();
        zip.start_file(format!("{app}/Demo"), options).unwrap();
        zip.write_all(&minimal_macho(macho_platform, cputype, is_64)).unwrap();
        zip.start_file(format!("{app}/_CodeSignature/CodeResources"), options).unwrap();
        zip.write_all(b"<plist/>").unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn parses_thin_and_fat_macho() {
        let thin = minimal_macho(7, 0x0100_000c, true);
        let info = parse_macho(&thin).unwrap();
        assert_eq!(info.architectures, vec!["arm64"]);
        assert_eq!(info.platforms, vec!["iossimulator"]);
        assert_eq!(info.min_os.as_deref(), Some("15.0.0"));

        let mut fat = Vec::new();
        fat.extend_from_slice(&FAT_MAGIC.to_be_bytes());
        fat.extend_from_slice(&1u32.to_be_bytes());
        let arch_offset = fat.len() + 20;
        fat.extend_from_slice(&0x0100_000c_u32.to_be_bytes());
        fat.extend_from_slice(&0u32.to_be_bytes());
        fat.extend_from_slice(&(arch_offset as u32).to_be_bytes());
        fat.extend_from_slice(&(thin.len() as u32).to_be_bytes());
        fat.extend_from_slice(&0u32.to_be_bytes());
        fat.extend_from_slice(&thin);
        let fat_info = parse_macho(&fat).unwrap();
        assert_eq!(fat_info.architectures, vec!["arm64"]);
        assert_eq!(fat_info.platforms, vec!["iossimulator"]);
    }

    #[test]
    fn inspects_simulator_ipa_and_rejects_device_compat() {
        let dir = tempdir().unwrap();
        let ipa = build_ipa(dir.path(), "demo-sim.ipa", "iphonesimulator", 7, 0x0100_000c, true);
        let info = inspect(&ipa).unwrap();
        assert_eq!(info.format, PackageFormat::Ipa);
        assert_eq!(info.app_name, "Demo App");
        assert_eq!(info.bundle_id, "com.example.demo");
        assert_eq!(info.version.as_deref(), Some("1.2.3"));
        assert_eq!(info.build_number.as_deref(), Some("42"));
        assert_eq!(info.target_platform, TargetPlatform::IosSimulator);
        assert_eq!(info.supported_architectures, vec!["arm64"]);
        assert!(info.signature_files_present);

        let remote = check_compatibility(&info, RuntimeKind::RemoteXcode);
        assert!(remote.compatible, "{:?}", remote.reasons);
        let legacy = check_compatibility(&info, RuntimeKind::LegacyHle);
        assert!(!legacy.compatible);
        let local = check_compatibility(&info, RuntimeKind::LocalCompatibility);
        assert!(!local.compatible);
    }

    #[test]
    fn device_arm64_build_is_not_compatible_with_remote_simulator() {
        let dir = tempdir().unwrap();
        let ipa = build_ipa(dir.path(), "demo-device.ipa", "iphoneos", 2, 0x0100_000c, true);
        let info = inspect(&ipa).unwrap();
        assert_eq!(info.target_platform, TargetPlatform::IosDevice);
        assert_eq!(info.supported_architectures, vec!["arm64"]);
        let remote = check_compatibility(&info, RuntimeKind::RemoteXcode);
        assert!(!remote.compatible);
        assert!(remote.reasons.iter().any(|r| r.contains("iphonesimulator")));
        let physical = check_compatibility(&info, RuntimeKind::PhysicalDevice);
        assert!(!physical.compatible);
    }

    #[test]
    fn legacy_check_requires_32bit_and_old_ios() {
        let mut info = PackageInfo {
            package_path: "x.ipa".into(),
            file_name: "x.ipa".into(),
            format: PackageFormat::Ipa,
            package_size_bytes: 1,
            app_name: "Old".into(),
            bundle_id: "com.example.old".into(),
            version: None,
            build_number: None,
            min_os_version: Some("3.1.3".into()),
            sdk_name: None,
            target_platform: TargetPlatform::IosDevice,
            supported_architectures: vec!["armv7".into()],
            device_families: vec![1],
            signature_status: String::new(),
            signature_files_present: false,
            encrypted_binary: Some(false),
            executable_name: Some("Old".into()),
            app_path_in_package: "Payload/Old.app".into(),
            icon_png_base64: None,
            warnings: vec![],
            analyzed_at: String::new(),
        };
        assert!(check_compatibility(&info, RuntimeKind::LegacyHle).compatible);
        info.min_os_version = Some("5.0".into());
        assert!(!check_compatibility(&info, RuntimeKind::LegacyHle).compatible);
        info.min_os_version = Some("3.1.3".into());
        info.supported_architectures = vec!["arm64".into()];
        assert!(!check_compatibility(&info, RuntimeKind::LegacyHle).compatible);
        info.supported_architectures = vec!["armv7".into()];
        info.encrypted_binary = Some(true);
        assert!(!check_compatibility(&info, RuntimeKind::LegacyHle).compatible);
    }

    #[test]
    fn rejects_path_traversal_and_missing_plist() {
        let dir = tempdir().unwrap();
        let bad = dir.path().join("bad.ipa");
        {
            let file = File::create(&bad).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default();
            zip.start_file("../evil.txt", options).unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }
        let error = inspect(&bad).unwrap_err().to_string();
        assert!(error.contains("escapes") || error.contains("absolute"), "{error}");

        let no_plist = dir.path().join("empty.zip");
        {
            let file = File::create(&no_plist).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default();
            zip.start_file("readme.txt", options).unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }
        let error = inspect(&no_plist).unwrap_err().to_string();
        assert!(error.contains("Info.plist"), "{error}");
    }

    #[test]
    fn corrupt_archive_returns_error() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("broken.ipa");
        fs::write(&path, b"this is not a zip archive").unwrap();
        assert!(inspect(&path).is_err());
    }
}
