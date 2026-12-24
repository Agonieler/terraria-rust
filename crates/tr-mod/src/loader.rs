//! TRMOD1 archives, folder discovery, dependency ordering and user preferences.
//! All integer fields are little-endian. The final FNV-1a covers every prior byte.
#![forbid(unsafe_code)]

use crate::manifest::{
    JsonValue, ModFormatError, ModIdRegistry, ModManifest, parse_json, to_json_pretty, valid_path,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSource {
    Builtin,
    Directory(PathBuf),
    Archive(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModPackage {
    pub manifest: ModManifest,
    pub wasm_bytes: Option<Vec<u8>>,
    /// Relative paths, including the assets/ prefix for directory assets.
    pub assets: BTreeMap<String, Vec<u8>>,
    pub source: ModSource,
}

#[derive(Debug)]
pub enum ModLoadError {
    Io(io::Error),
    Manifest(ModFormatError),
    Invalid(&'static str),
}

impl fmt::Display for ModLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Manifest(e) => write!(f, "mod.json: {e}"),
            Self::Invalid(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ModLoadError {}

impl From<io::Error> for ModLoadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<ModFormatError> for ModLoadError {
    fn from(e: ModFormatError) -> Self {
        Self::Manifest(e)
    }
}

use ModLoadError::Invalid;

const MAGIC: &[u8; 8] = b"TRMOD1\0\0";
const VERSION: u16 = 1;

fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
    })
}

/// Returns an empty buffer for an invalid package. Use [try_encode_trmod]
/// when the caller needs diagnostics before writing the file.
pub fn encode_trmod(pkg: &ModPackage) -> Vec<u8> {
    try_encode_trmod(pkg).unwrap_or_default()
}

pub fn try_encode_trmod(pkg: &ModPackage) -> Result<Vec<u8>, ModLoadError> {
    pkg.manifest.validate()?;
    let json = pkg.manifest.to_json();
    let mut entries = BTreeMap::from([("mod.json", json.as_bytes())]);
    match (&pkg.manifest.wasm_entry, &pkg.wasm_bytes) {
        (Some(name), Some(bytes)) => {
            entries.insert(name.as_str(), bytes);
        }
        (None, None) => {}
        _ => {
            return Err(Invalid(
                "wasm_entry and Wasm bytes must be supplied together",
            ));
        }
    }
    for (name, bytes) in &pkg.assets {
        if !valid_path(name) {
            return Err(Invalid("invalid asset path"));
        }
        if entries.insert(name, bytes).is_some() {
            return Err(Invalid("duplicate entry path"));
        }
    }
    let count = u32::try_from(entries.len()).map_err(|_| Invalid("too many entries"))?;
    let mut out = MAGIC.to_vec();
    out.extend(VERSION.to_le_bytes());
    out.extend(count.to_le_bytes());
    for (name, bytes) in entries {
        let path_len = u16::try_from(name.len()).map_err(|_| Invalid("entry path too long"))?;
        let size = u32::try_from(bytes.len()).map_err(|_| Invalid("entry too large"))?;
        out.extend(path_len.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend(size.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out.extend(checksum(&out).to_le_bytes());
    Ok(out)
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> Result<&'a [u8], ModLoadError> {
    let (bytes, rest) = input
        .split_at_checked(size)
        .ok_or(Invalid("truncated TRMOD1 archive"))?;
    *input = rest;
    Ok(bytes)
}

fn read_u16(input: &mut &[u8]) -> Result<u16, ModLoadError> {
    Ok(u16::from_le_bytes(take(input, 2)?.try_into().unwrap()))
}

fn read_u32(input: &mut &[u8]) -> Result<u32, ModLoadError> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into().unwrap()))
}

pub fn decode_trmod(bytes: &[u8], path: PathBuf) -> Result<ModPackage, ModLoadError> {
    if bytes.len() < 18 {
        return Err(Invalid("truncated TRMOD1 header"));
    }
    let (mut data, mut trailer) = bytes.split_at(bytes.len() - 4);
    if checksum(data) != read_u32(&mut trailer)? {
        return Err(Invalid("TRMOD1 checksum mismatch"));
    }
    if take(&mut data, 8)? != MAGIC || read_u16(&mut data)? != VERSION {
        return Err(Invalid("invalid TRMOD1 magic or version"));
    }
    let count = read_u32(&mut data)?;
    // Borrow the payload until the complete table and manifest have been
    // checked. No allocation is sized by an untrusted length or entry count.
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let len = usize::from(read_u16(&mut data)?);
        let name = std::str::from_utf8(take(&mut data, len)?)
            .map_err(|_| Invalid("non-UTF-8 entry path"))?;
        if !valid_path(name) {
            return Err(Invalid("invalid entry path"));
        }
        let size = read_u32(&mut data)? as usize;
        if entries.insert(name, take(&mut data, size)?).is_some() {
            return Err(Invalid("duplicate entry path"));
        }
    }
    if !data.is_empty() {
        return Err(Invalid("trailing TRMOD1 data"));
    }
    let json = entries
        .remove("mod.json")
        .ok_or(Invalid("missing mod.json"))?;
    let manifest = ModManifest::from_json(
        std::str::from_utf8(json).map_err(|_| Invalid("non-UTF-8 mod.json"))?,
    )?;
    let wasm_bytes = manifest
        .wasm_entry
        .as_deref()
        .map(|name| {
            entries
                .remove(name)
                .map(<[u8]>::to_vec)
                .ok_or(Invalid("missing wasm_entry file"))
        })
        .transpose()?;
    Ok(ModPackage {
        manifest,
        wasm_bytes,
        assets: entries
            .into_iter()
            .map(|(name, bytes)| (name.into(), bytes.to_vec()))
            .collect(),
        source: ModSource::Archive(path),
    })
}

// Check every component, including intermediate directories of a Wasm entry.
// Neither discovery nor asset traversal follows symlinks out of the pack.
fn read_regular(root: &Path, relative: &str) -> Result<Vec<u8>, ModLoadError> {
    if !valid_path(relative) {
        return Err(Invalid("invalid relative path"));
    }
    let mut parts = relative.split('/');
    let filename = parts.next_back().ok_or(Invalid("missing file name"))?;
    let mut path = root.to_owned();
    for part in parts {
        path.push(part);
        if !fs::symlink_metadata(&path)?.is_dir() {
            return Err(Invalid("expected directory in mod path"));
        }
    }
    path.push(filename);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(Invalid("expected regular file in mod directory"));
    }
    Ok(fs::read(path)?)
}

fn load_directory(root: PathBuf) -> Result<ModPackage, ModLoadError> {
    let bytes = read_regular(&root, "mod.json")?;
    let manifest = ModManifest::from_json(
        std::str::from_utf8(&bytes).map_err(|_| Invalid("non-UTF-8 mod.json"))?,
    )?;
    let wasm_bytes = manifest
        .wasm_entry
        .as_deref()
        .map(|name| read_regular(&root, name))
        .transpose()?;
    let mut assets = BTreeMap::new();
    let mut dirs = Vec::new();
    match fs::symlink_metadata(root.join("assets")) {
        Ok(meta) if meta.is_dir() => dirs.push(String::from("assets")),
        Ok(_) => return Err(Invalid("expected assets directory")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| Invalid("non-UTF-8 asset name"))?;
            let path = format!("{dir}/{name}");
            if !valid_path(&path) {
                return Err(Invalid("invalid asset path"));
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && manifest.wasm_entry.as_ref() != Some(&path) {
                assets.insert(path, fs::read(entry.path())?);
            }
        }
    }
    Ok(ModPackage {
        manifest,
        wasm_bytes,
        assets,
        source: ModSource::Directory(root),
    })
}

#[derive(Debug, Clone)]
pub struct InstalledMod {
    pub package: ModPackage,
    /// User preference, retained even when dependencies cannot currently load.
    pub enabled: bool,
    /// Effective dependency order, or usize::MAX for an inactive mod.
    pub load_order: usize,
    pub load_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModManager {
    pub mods_dir: PathBuf,
    /// User priority order. Use [Self::enabled_packages] for execution order.
    pub mods: Vec<InstalledMod>,
    pub registry: ModIdRegistry,
}

fn preferences(path: &Path) -> BTreeMap<String, (bool, usize)> {
    let mut state = BTreeMap::new();
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return state;
    }
    let Some(json) = fs::read_to_string(path)
        .ok()
        .and_then(|s| parse_json(&s).ok())
    else {
        return state;
    };
    let mut add = |id: String, value: &JsonValue, default_order| {
        let (enabled, order) = match value {
            JsonValue::Bool(enabled) => (*enabled, default_order),
            JsonValue::Object(fields) => {
                let Some(JsonValue::Bool(enabled)) = fields.get("enabled") else {
                    return;
                };
                let order = match fields.get("order") {
                    Some(JsonValue::Integer(n)) => usize::try_from(*n).unwrap_or(default_order),
                    _ => default_order,
                };
                (*enabled, order)
            }
            _ => return,
        };
        state.insert(id, (enabled, order));
    };
    match json {
        JsonValue::Array(entries) => {
            for (i, entry) in entries.iter().enumerate() {
                if let JsonValue::Object(fields) = entry {
                    if let Some(JsonValue::String(id)) = fields.get("id") {
                        add(id.clone(), entry, i);
                    }
                }
            }
        }
        JsonValue::Object(entries) => {
            for (id, entry) in entries {
                add(id, &entry, usize::MAX);
            }
        }
        _ => {}
    }
    state
}

impl ModManager {
    pub fn discover(mods_dir: impl Into<PathBuf>, builtins: Vec<ModPackage>) -> Self {
        Self::discover_with_errors(mods_dir, builtins).0
    }

    /// Return diagnostics for files without a usable package separately from
    /// dependency errors on installed mods. A missing Mods/ is a first run.
    pub fn discover_with_errors(
        mods_dir: impl Into<PathBuf>,
        builtins: Vec<ModPackage>,
    ) -> (Self, Vec<(PathBuf, ModLoadError)>) {
        let mods_dir = mods_dir.into();
        let mut errors = Vec::new();
        let mut paths = Vec::new();
        match fs::read_dir(&mods_dir) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => paths.push(entry.path()),
                        Err(e) => errors.push((mods_dir.clone(), e.into())),
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => errors.push((mods_dir.clone(), e.into())),
        }
        paths.sort();
        let mut packages = BTreeMap::new();
        for path in paths {
            let result = fs::symlink_metadata(&path)
                .map_err(ModLoadError::from)
                .and_then(|meta| {
                    if meta.is_dir() && path.join("mod.json").try_exists()? {
                        load_directory(path.clone()).map(Some)
                    } else if meta.is_file() && path.extension().is_some_and(|ext| ext == "trmod") {
                        decode_trmod(&fs::read(&path)?, path.clone()).map(Some)
                    } else {
                        Ok(None)
                    }
                });
            match result {
                Ok(Some(pkg)) => {
                    // The lexicographically first valid disk source wins.
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        packages.entry(pkg.manifest.id.clone())
                    {
                        slot.insert(pkg);
                    } else {
                        errors.push((path, Invalid("duplicate disk mod id")));
                    }
                }
                Ok(None) => {}
                Err(e) => errors.push((path, e)),
            }
        }
        for pkg in builtins {
            packages.entry(pkg.manifest.id.clone()).or_insert(pkg);
        }
        let state = preferences(&mods_dir.join("enabled.json"));
        let mut mods: Vec<_> = packages
            .into_iter()
            .map(|(id, package)| {
                let (enabled, load_order) = state.get(&id).copied().unwrap_or((true, usize::MAX));
                InstalledMod {
                    package,
                    enabled,
                    load_order,
                    load_error: None,
                }
            })
            .collect();
        // Stable sort retains ID order for ties and newly installed mods.
        mods.sort_by_key(|m| m.load_order);
        let mut manager = Self {
            mods_dir,
            mods,
            registry: ModIdRegistry::default(),
        };
        manager.rebuild_registry();
        (manager, errors)
    }

    fn index(&self, mod_id: &str) -> Option<usize> {
        self.mods
            .iter()
            .position(|m| m.package.manifest.id == mod_id)
    }

    pub fn set_enabled(&mut self, mod_id: &str, enabled: bool) -> bool {
        let Some(i) = self.index(mod_id) else {
            return false;
        };
        self.mods[i].enabled = enabled;
        self.rebuild_registry();
        true
    }

    pub fn toggle_enabled(&mut self, mod_id: &str) -> Option<bool> {
        let i = self.index(mod_id)?;
        let enabled = !self.mods[i].enabled;
        self.mods[i].enabled = enabled;
        self.rebuild_registry();
        Some(enabled)
    }

    pub fn move_priority(&mut self, mod_id: &str, delta: i32) -> bool {
        let Some(i) = self.index(mod_id) else {
            return false;
        };
        let target = i
            .saturating_add_signed(delta as isize)
            .min(self.mods.len() - 1);
        if target == i {
            return false;
        }
        let entry = self.mods.remove(i);
        self.mods.insert(target, entry);
        self.rebuild_registry();
        true
    }

    pub fn save_enabled_state(&self) -> io::Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let entries = self
            .mods
            .iter()
            .enumerate()
            .map(|(order, m)| {
                JsonValue::Object(BTreeMap::from([
                    (
                        "id".into(),
                        JsonValue::String(m.package.manifest.id.clone()),
                    ),
                    ("enabled".into(), JsonValue::Bool(m.enabled)),
                    ("order".into(), JsonValue::Integer(order as i128)),
                ]))
            })
            .collect();
        let json = to_json_pretty(&JsonValue::Array(entries));
        fs::create_dir_all(&self.mods_dir)?;
        // Replace only a complete file, even when an earlier save was interrupted.
        let (temporary, mut file) = loop {
            let name = format!(
                ".enabled-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = self.mods_dir.join(name);
            match fs::File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        };
        let result = file
            .write_all(json.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let result =
            result.and_then(|()| fs::rename(&temporary, self.mods_dir.join("enabled.json")));
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn enabled_packages(&self) -> Vec<&ModPackage> {
        let mut active: Vec<_> = self
            .mods
            .iter()
            .filter(|m| m.enabled && m.load_error.is_none())
            .collect();
        active.sort_unstable_by_key(|m| m.load_order);
        active.into_iter().map(|m| &m.package).collect()
    }

    /// Kahn's algorithm with user priority as the ready-queue tie breaker.
    /// Failed prerequisites transitively block dependents without changing
    /// their preferences. No recursion is needed even for deep or cyclic graphs.
    pub fn rebuild_registry(&mut self) {
        self.registry = ModIdRegistry::new();
        let count = self.mods.len();
        let mut pending = vec![0usize; count];
        let mut dependents = vec![Vec::new(); count];
        let mut ready = BTreeSet::new();
        let ids: BTreeMap<_, _> = self
            .mods
            .iter()
            .enumerate()
            .map(|(i, m)| (m.package.manifest.id.clone(), (i, m.enabled)))
            .collect();
        for (i, m) in self.mods.iter_mut().enumerate() {
            m.load_error = None;
            m.load_order = usize::MAX;
            if !m.enabled {
                continue;
            }
            for id in &m.package.manifest.dependencies {
                match ids.get(id) {
                    None => m.load_error = Some(format!("missing dependency {id}")),
                    Some((_, false)) => m.load_error = Some(format!("disabled dependency {id}")),
                    Some(&(parent, true)) => {
                        pending[i] += 1;
                        dependents[parent].push(i);
                    }
                }
            }
            if pending[i] == 0 {
                ready.insert(i);
            }
        }
        let mut order = 0;
        while let Some(i) = ready.pop_first() {
            let m = &mut self.mods[i];
            if m.load_error.is_none() {
                match self.registry.register(&m.package.manifest) {
                    Ok(()) => {
                        m.load_order = order;
                        order += 1;
                    }
                    Err(e) => m.load_error = Some(e.to_string()),
                }
            }
            let failed = m.load_error.is_some();
            for &child in &dependents[i] {
                if failed && self.mods[child].load_error.is_none() {
                    self.mods[child].load_error = Some(format!(
                        "failed dependency {}",
                        self.mods[i].package.manifest.id
                    ));
                }
                pending[child] -= 1;
                if pending[child] == 0 {
                    ready.insert(child);
                }
            }
        }
        for (m, n) in self.mods.iter_mut().zip(pending) {
            if n != 0 && m.load_error.is_none() {
                m.load_error = Some("dependency cycle or blocked by a dependency cycle".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{MOD_ITEM_ID_START, MOD_NPC_ID_START, ModItemDef, ModNpcDef};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "tr-mod-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn mods(&self) -> PathBuf {
            self.0.join("Mods")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn package(id: &str, dependencies: &[&str]) -> ModPackage {
        ModPackage {
            manifest: ModManifest {
                id: id.into(),
                dependencies: dependencies.iter().map(|s| s.to_string()).collect(),
                items: vec![ModItemDef {
                    key: "ore".into(),
                    ..Default::default()
                }],
                npcs: vec![ModNpcDef {
                    key: "npc".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            wasm_bytes: None,
            assets: BTreeMap::new(),
            source: ModSource::Builtin,
        }
    }

    fn pack_with_files() -> ModPackage {
        let mut pkg = package("base", &[]);
        pkg.manifest.wasm_entry = Some("code/main.wasm".into());
        pkg.wasm_bytes = Some(b"\0asm\x01\0\0\0".to_vec());
        pkg.assets
            .insert("assets/icons/雪.png".into(), vec![0, 255, 2]);
        pkg.assets.insert("assets/empty".into(), vec![]);
        pkg
    }

    fn active(manager: &ModManager) -> Vec<&str> {
        manager
            .enabled_packages()
            .iter()
            .map(|p| p.manifest.id.as_str())
            .collect()
    }

    fn signed(mut bytes: Vec<u8>) -> Vec<u8> {
        bytes.extend(checksum(&bytes).to_le_bytes());
        bytes
    }

    fn archive(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut bytes = b"TRMOD1\0\0\x01\x00".to_vec();
        bytes.extend((entries.len() as u32).to_le_bytes());
        for (name, value) in entries {
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend_from_slice(name);
            bytes.extend((value.len() as u32).to_le_bytes());
            bytes.extend_from_slice(value);
        }
        signed(bytes)
    }

    #[test]
    fn archive_round_trip_is_byte_stable() {
        assert_eq!(checksum(b"hello"), 0x4f9f2cab);
        let mut pkg = pack_with_files();
        let bytes = encode_trmod(&pkg);
        assert_eq!(&bytes[..14], b"TRMOD1\0\0\x01\0\x04\0\0\0");
        let path = PathBuf::from("base.trmod");
        let decoded = decode_trmod(&bytes, path.clone()).unwrap();
        pkg.source = ModSource::Archive(path);
        assert_eq!(decoded, pkg);
        assert_eq!(encode_trmod(&decoded), bytes);
    }

    #[test]
    fn checksum_catches_corruption_in_header_payload_and_trailer() {
        let original = encode_trmod(&pack_with_files());
        for i in [0, 12, 23, original.len() - 5, original.len() - 1] {
            let mut corrupted = original.clone();
            corrupted[i] ^= 1;
            let err = decode_trmod(&corrupted, PathBuf::new()).unwrap_err();
            assert!(err.to_string().contains("checksum"));
        }
    }

    const JSON: (&[u8], &[u8]) = (b"mod.json", br#"{"id":"x"}"#);

    #[test]
    fn unsafe_paths_fail_even_with_a_valid_checksum() {
        for path in [
            "", "..", "../file", "a/../b", "/root", "a\\b", "C:/x", "a//b", "./x", "a\0b",
        ] {
            let bytes = archive(&[JSON, (path.as_bytes(), b"bad")]);
            assert!(
                matches!(
                    decode_trmod(&bytes, PathBuf::new()),
                    Err(Invalid("invalid entry path"))
                ),
                "{path}"
            );
            let mut pkg = package("x", &[]);
            pkg.assets.insert(path.into(), vec![]);
            assert!(try_encode_trmod(&pkg).is_err());
        }
    }

    #[test]
    fn malformed_archives_fail_without_partial_packages() {
        for bytes in [
            archive(&[]),
            archive(&[JSON, JSON]),
            archive(&[JSON, (b"\xff", b"x")]),
            archive(&[(b"mod.json", b"\xff")]),
            archive(&[(b"mod.json", br#"{"id":"x","wasm_entry":"missing.wasm"}"#)]),
            archive(&[(b"mod.json", br#"{"id":"x","wasm_entry":"../bad.wasm"}"#)]),
        ] {
            assert!(decode_trmod(&bytes, PathBuf::new()).is_err());
        }
        let mut data = archive(&[JSON]);
        data.truncate(data.len() - 4);
        for end in 0..data.len() {
            assert!(decode_trmod(&signed(data[..end].to_vec()), PathBuf::new()).is_err());
        }
        for (i, size) in [(0, 1), (8, 2), (10, 4), (14, 2), (24, 4)] {
            let mut copy = data.clone();
            copy[i..i + size].fill(255);
            assert!(decode_trmod(&signed(copy), PathBuf::new()).is_err());
        }
        data.push(0);
        assert!(decode_trmod(&signed(data), PathBuf::new()).is_err());
    }

    #[test]
    fn encoder_rejects_conflicting_and_unrepresentable_entries() {
        let mut pkg = pack_with_files();
        for name in [
            "mod.json".into(),
            "code/main.wasm".into(),
            "a".repeat(65536),
        ] {
            pkg.assets.insert(name.clone(), vec![]);
            assert!(try_encode_trmod(&pkg).is_err());
            pkg.assets.remove(&name);
        }
        pkg.wasm_bytes = None;
        assert!(encode_trmod(&pkg).is_empty());
    }

    #[test]
    fn discovers_directory_archive_and_builtin_with_disk_override() {
        let tmp = TempDir::new();
        let dir = tmp.mods().join("folder");
        let mut base = pack_with_files();
        fs::create_dir_all(dir.join("assets/icons")).unwrap();
        fs::create_dir_all(dir.join("code")).unwrap();
        fs::write(dir.join("mod.json"), base.manifest.to_json()).unwrap();
        fs::write(
            dir.join("code/main.wasm"),
            base.wasm_bytes.as_ref().unwrap(),
        )
        .unwrap();
        for (name, data) in &base.assets {
            fs::write(dir.join(name), data).unwrap();
        }
        let addon = package("addon", &["base"]);
        let path = tmp.mods().join("first.trmod");
        fs::write(&path, encode_trmod(&addon)).unwrap();
        fs::write(tmp.mods().join("bad.trmod"), b"corrupt").unwrap();
        fs::write(tmp.mods().join("ignored.txt"), b"ignored").unwrap();
        let builtins = vec![package("base", &[]), package("extra", &["addon"])];
        let (manager, errors) = ModManager::discover_with_errors(tmp.mods(), builtins.clone());
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, tmp.mods().join("bad.trmod"));
        assert_eq!(active(&manager), ["base", "addon", "extra"]);
        base.source = ModSource::Directory(dir);
        let loaded = manager.enabled_packages();
        assert_eq!(*loaded[0], base);
        assert_eq!(loaded[1].source, ModSource::Archive(path));
        assert_eq!(loaded[2].source, ModSource::Builtin);

        let again = ModManager::discover(tmp.mods(), builtins);
        for (i, id) in ["base", "addon", "extra"].iter().enumerate() {
            for m in [&manager, &again] {
                assert_eq!(
                    m.registry.item_id(id, "ore"),
                    Some(MOD_ITEM_ID_START + i as u16)
                );
                assert_eq!(
                    m.registry.npc_id(id, "npc"),
                    Some(MOD_NPC_ID_START + i as u16)
                );
            }
        }
    }

    #[test]
    fn registry_rejects_invalid_builtin_and_recovers_after_repair() {
        use crate::manifest::{ItemRef, ModRecipeDef};

        let tmp = TempDir::new();
        let mut base = package("base", &[]);
        base.manifest.recipes.push(ModRecipeDef {
            result: ItemRef::Modded {
                mod_id: "bad:id".into(),
                key: "ore".into(),
            },
            ..Default::default()
        });
        assert!(try_encode_trmod(&base).is_err());
        let mut manager = ModManager::discover(tmp.mods(), vec![base, package("child", &["base"])]);
        assert!(active(&manager).is_empty());
        assert!(manager.mods.iter().all(|m| m.load_error.is_some()));
        manager.mods[0].package.manifest.recipes[0].result = "base:ore".parse().unwrap();
        manager.rebuild_registry();
        assert_eq!(active(&manager), ["base", "child"]);
        let result = &manager.mods[0].package.manifest.recipes[0].result;
        assert_eq!(
            manager.registry.resolve_item(result),
            Some(MOD_ITEM_ID_START)
        );
    }

    #[test]
    fn duplicate_disk_sources_have_a_deterministic_winner() {
        let tmp = TempDir::new();
        let bytes = encode_trmod(&package("same", &[]));
        fs::create_dir(tmp.mods()).unwrap();
        for name in ["z.trmod", "a.trmod"] {
            fs::write(tmp.mods().join(name), &bytes).unwrap();
        }
        let (manager, errors) =
            ModManager::discover_with_errors(tmp.mods(), vec![package("same", &[])]);
        assert_eq!(active(&manager), ["same"]);
        assert_eq!(
            manager.mods[0].package.source,
            ModSource::Archive(tmp.mods().join("a.trmod"))
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, tmp.mods().join("z.trmod"));
    }

    #[test]
    fn missing_disabled_and_broken_dependencies_do_not_poison_other_mods() {
        let tmp = TempDir::new();
        let mut manager = ModManager::discover(
            tmp.mods(),
            vec![
                package("good", &[]),
                package("bad", &["missing"]),
                package("child", &["bad"]),
                package("addon", &["good"]),
            ],
        );
        assert_eq!(active(&manager), ["good", "addon"]);
        assert!(
            manager.mods[manager.index("bad").unwrap()]
                .load_error
                .as_ref()
                .unwrap()
                .contains("missing")
        );
        assert!(
            manager.mods[manager.index("child").unwrap()]
                .load_error
                .is_some()
        );
        assert_eq!(manager.toggle_enabled("good"), Some(false));
        assert!(active(&manager).is_empty());
        assert!(manager.registry.item_def(MOD_ITEM_ID_START).is_none());
        let addon = &manager.mods[manager.index("addon").unwrap()];
        assert!(addon.enabled && addon.load_error.as_ref().unwrap().contains("disabled"));
        assert!(manager.set_enabled("good", true));
        assert_eq!(active(&manager), ["good", "addon"]);
        assert_eq!(manager.toggle_enabled("unknown"), None);
        assert!(!manager.set_enabled("unknown", true));
        assert!(!manager.move_priority("unknown", -1));
    }

    #[test]
    fn cycles_self_edges_and_their_dependents_are_isolated() {
        let tmp = TempDir::new();
        let manager = ModManager::discover(
            tmp.mods(),
            vec![
                package("a", &["b"]),
                package("b", &["a"]),
                package("c", &["b"]),
                package("d", &["d"]),
                package("ok", &[]),
            ],
        );
        assert_eq!(active(&manager), ["ok"]);
        for entry in &manager.mods[..4] {
            assert!(entry.load_error.as_ref().unwrap().contains("cycle"));
        }
        assert_eq!(
            manager.registry.item_id("ok", "ore"),
            Some(MOD_ITEM_ID_START)
        );
    }

    #[test]
    fn priority_toggle_and_effective_ids_survive_repeated_saves() {
        let tmp = TempDir::new();
        let packages = vec![
            package("c", &[]),
            package("a", &["b"]),
            package("b", &[]),
            package("d", &[]),
        ];
        let mut manager = ModManager::discover(tmp.mods(), packages.clone());
        assert_eq!(active(&manager), ["b", "a", "c", "d"]);
        assert!(manager.move_priority("c", i32::MIN));
        assert!(!manager.move_priority("c", -1));
        assert!(manager.move_priority("b", i32::MAX));
        manager.save_enabled_state().unwrap();
        assert_eq!(manager.toggle_enabled("d"), Some(false));
        manager.save_enabled_state().unwrap();
        let restored = ModManager::discover(tmp.mods(), packages);
        assert_eq!(active(&restored), ["c", "b", "a"]);
        assert_eq!(
            restored
                .mods
                .iter()
                .map(|m| m.package.manifest.id.as_str())
                .collect::<Vec<_>>(),
            ["c", "a", "d", "b"]
        );
        assert!(!restored.mods[2].enabled);
        assert_eq!(restored.registry.item_id("a", "ore"), Some(10_002));
        assert_eq!(restored.registry.item_id("d", "ore"), None);
        assert_eq!(fs::read_dir(tmp.mods()).unwrap().count(), 1);
    }

    #[test]
    fn map_preferences_and_invalid_state_fallback() {
        let tmp = TempDir::new();
        fs::create_dir(tmp.mods()).unwrap();
        let file = tmp.mods().join("enabled.json");
        let packages = vec![package("a", &[]), package("b", &[]), package("c", &[])];
        fs::write(&file, r#"{"b":false,"c":{"enabled":true,"order":0}}"#).unwrap();
        assert_eq!(
            active(&ModManager::discover(tmp.mods(), packages.clone())),
            ["c", "a"]
        );
        fs::write(&file, b"{").unwrap();
        assert_eq!(
            active(&ModManager::discover(tmp.mods(), packages)),
            ["a", "b", "c"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn directory_does_not_follow_symlinks_to_external_code_or_assets() {
        use std::os::unix::fs::symlink;
        let tmp = TempDir::new();
        let dir = tmp.mods().join("pack");
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(tmp.0.join("code.wasm"), b"outside").unwrap();
        symlink(&tmp.0, dir.join("linked")).unwrap();
        symlink(tmp.0.join("code.wasm"), dir.join("assets/bad")).unwrap();
        fs::write(
            dir.join("mod.json"),
            br#"{"id":"x","wasm_entry":"linked/code.wasm"}"#,
        )
        .unwrap();
        assert!(ModManager::discover(tmp.mods(), vec![]).mods.is_empty());
        fs::write(dir.join("mod.json"), JSON.1).unwrap();
        let manager = ModManager::discover(tmp.mods(), vec![]);
        assert_eq!(active(&manager), ["x"]);
        assert!(manager.mods[0].package.assets.is_empty());
    }
}
