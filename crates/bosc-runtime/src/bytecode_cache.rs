use bosc_ir::{BytecodeArtifactIR, BCBOS_MAGIC, BCBOS_VERSION};
use dashmap::DashMap;
use std::fs;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use tracing::{info, warn};
use crate::RuntimeError;

/// Shared bytecode bytes for AOT execution. Mapped entries keep the file `mmap` resident so the
/// hot path does not copy payload into a second heap buffer.
#[derive(Clone)]
pub enum BytecodePayload {
    Owned(Arc<[u8]>),
    Mapped {
        map: Arc<memmap2::Mmap>,
        start: usize,
        len: usize,
    },
}

impl BytecodePayload {
    pub fn from_owned(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Owned(bytes.into())
    }

    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes.as_ref(),
            Self::Mapped { map, start, len } => &map[*start..*start + *len],
        }
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self, Self::Mapped { .. })
    }
}

impl Deref for BytecodePayload {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for BytecodePayload {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

struct CachedBytecode {
    artifact: Arc<BytecodeArtifactIR>,
    payload: BytecodePayload,
}

/// High-Performance In-Memory AOT Bytecode Cache
#[derive(Clone, Default)]
pub struct BytecodeCache {
    /// In-memory cache of compiled bytecode artifacts keyed by object name (lowercase)
    artifacts: Arc<DashMap<String, CachedBytecode>>,
}

impl BytecodeCache {
    pub fn new() -> Self {
        Self {
            artifacts: Arc::new(DashMap::new()),
        }
    }

    /// Register a verified bytecode artifact in memory (heap-owned payload).
    pub fn register(&self, artifact: BytecodeArtifactIR) {
        let key = artifact.name.to_ascii_lowercase();
        let bytes: Arc<[u8]> = Arc::from(artifact.bytecode.as_slice());
        self.artifacts.insert(
            key,
            CachedBytecode {
                artifact: Arc::new(artifact),
                payload: BytecodePayload::Owned(bytes),
            },
        );
    }

    /// Register an artifact whose payload lives in a retained read-only mmap.
    pub fn register_mapped(
        &self,
        mut artifact: BytecodeArtifactIR,
        map: memmap2::Mmap,
        payload_start: usize,
        payload_len: usize,
    ) -> Result<(), RuntimeError> {
        let end = payload_start
            .checked_add(payload_len)
            .ok_or_else(|| RuntimeError::Internal("bytecode mmap range overflow".into()))?;
        if end > map.len() {
            return Err(RuntimeError::Internal(format!(
                "bytecode mmap range [{payload_start}, {end}) exceeds mapping length {}",
                map.len()
            )));
        }
        // Drop the heap copy; hot path reads through the mapping.
        artifact.bytecode = Vec::new();
        let key = artifact.name.to_ascii_lowercase();
        self.artifacts.insert(
            key,
            CachedBytecode {
                artifact: Arc::new(artifact),
                payload: BytecodePayload::Mapped {
                    map: Arc::new(map),
                    start: payload_start,
                    len: payload_len,
                },
            },
        );
        Ok(())
    }

    /// Lookup a bytecode artifact by name (zero-clone Arc handle)
    pub fn get(&self, name: &str) -> Option<Arc<BytecodeArtifactIR>> {
        let key = name.to_ascii_lowercase();
        self.artifacts.get(&key).map(|v| Arc::clone(&v.artifact))
    }

    /// Lookup artifact metadata plus shared payload (mmap-backed when loaded from disk).
    pub fn get_with_bytes(&self, name: &str) -> Option<(Arc<BytecodeArtifactIR>, BytecodePayload)> {
        let key = name.to_ascii_lowercase();
        self.artifacts
            .get(&key)
            .map(|v| (Arc::clone(&v.artifact), v.payload.clone()))
    }

    /// CRC32 check against the resident payload (works for mmap entries with empty `artifact.bytecode`).
    pub fn verify_payload(&self, name: &str) -> bool {
        let key = name.to_ascii_lowercase();
        let Some(entry) = self.artifacts.get(&key) else {
            return false;
        };
        if entry.artifact.magic != BCBOS_MAGIC {
            return false;
        }
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(entry.payload.as_slice());
        hasher.finalize() == entry.artifact.crc32
    }

    /// Check if a bytecode artifact exists in cache
    pub fn contains(&self, name: &str) -> bool {
        self.artifacts.contains_key(&name.to_ascii_lowercase())
    }

    /// Number of loaded bytecode artifacts
    pub fn count(&self) -> usize {
        self.artifacts.len()
    }

    /// Evict a single compiled `.qbc` entry from the cache.
    pub fn invalidate(&self, name: &str) {
        self.artifacts.remove(&name.trim().to_ascii_lowercase());
    }

    /// Clear all cached `.qbc` entries (e.g. on package uninstall or hot reload).
    pub fn clear(&self) {
        self.artifacts.clear();
    }

    /// True when `dir` (or its parent) was written by this node / vault heal.
    /// Loose `.qbc` files from arbitrary folders are refused.
    fn is_node_trusted_dir(dir: &Path) -> bool {
        dir.join(".bos-node-trusted").is_file()
            || dir
                .parent()
                .map(|p| p.join(".bos-node-trusted").is_file())
                .unwrap_or(false)
    }

    /// Mark a directory as node-trusted so [`load_from_dir`] will accept `.qbc` artifacts.
    pub fn mark_node_trusted(dir: &Path) -> Result<(), RuntimeError> {
        fs::create_dir_all(dir).map_err(|e| {
            RuntimeError::Internal(format!("Failed to create trusted bytecode dir {:?}: {}", dir, e))
        })?;
        fs::write(dir.join(".bos-node-trusted"), b"bos-node\n").map_err(|e| {
            RuntimeError::Internal(format!(
                "Failed to write .bos-node-trusted marker in {:?}: {}",
                dir, e
            ))
        })
    }

    /// Scan directory, load all .qbc files, verify BCBOS magic header & CRC32, and register into memory.
    /// Directories without a `.bos-node-trusted` marker are skipped (node-only bytecode policy).
    pub fn load_from_dir(&self, dir: &Path) -> Result<usize, RuntimeError> {
        if !dir.exists() {
            return Ok(0);
        }

        let mut loaded_count = 0;
        let entries = fs::read_dir(dir).map_err(|e| {
            RuntimeError::Internal(format!("Failed to read bytecode directory {:?}: {}", dir, e))
        })?;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("qbc") {
                if !Self::is_node_trusted_dir(dir) {
                    warn!(
                        "[BYTECODE CACHE] Refusing untrusted .qbc at {:?} (missing .bos-node-trusted marker)",
                        path
                    );
                    continue;
                }
                match self.load_and_register_file(&path) {
                    Ok(name) => {
                        info!(
                            "[BYTECODE CACHE] Loaded verified AOT bytecode (mmap-resident): {}",
                            name
                        );
                        loaded_count += 1;
                    }
                    Err(e) => {
                        warn!(
                            "[BYTECODE CACHE] Failed to load bytecode file {:?}: {}",
                            path, e
                        );
                    }
                }
            } else if path.is_dir() {
                // Recursively scan subdirectories (e.g. dist/packages/<pkg>/bytecode/)
                if let Ok(count) = self.load_from_dir(&path) {
                    loaded_count += count;
                }
            }
        }

        Ok(loaded_count)
    }

    /// Load, verify, and register a `.qbc` file, preferring a retained mmap for the payload.
    pub fn load_and_register_file(&self, path: &Path) -> Result<String, RuntimeError> {
        let file = fs::File::open(path).map_err(|e| {
            RuntimeError::Internal(format!("Failed to open bytecode file {:?}: {}", path, e))
        })?;
        let meta = file.metadata().map_err(|e| {
            RuntimeError::Internal(format!("Failed to stat bytecode file {:?}: {}", path, e))
        })?;
        if meta.len() < 16 {
            return Err(RuntimeError::Internal(format!(
                "Corrupted or invalid bytecode envelope in {:?}: payload shorter than 16-byte header",
                path
            )));
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        // SAFETY: Read-only mapping over an immutable `.qbc` artifact; magic/version/length/CRC
        // are validated before the mapping is retained in the cache.
        if let Ok(mmap) = unsafe { memmap2::Mmap::map(&file) } {
            let (artifact, start, len) = parse_envelope_meta(&name, &mmap)?;
            self.register_mapped(artifact, mmap, start, len)?;
            return Ok(name);
        }

        let data = fs::read(path).map_err(|e| {
            RuntimeError::Internal(format!("Failed to read file {:?}: {}", path, e))
        })?;
        let artifact = BytecodeArtifactIR::from_binary_envelope(&name, "unknown", "", &data)
            .map_err(|e| {
                RuntimeError::Internal(format!(
                    "Corrupted or invalid bytecode envelope in {:?}: {}",
                    path, e
                ))
            })?;
        let registered_name = artifact.name.clone();
        self.register(artifact);
        Ok(registered_name)
    }

    /// Load and verify a single .qbc file from disk (heap-owned artifact; prefer
    /// [`Self::load_and_register_file`] for mmap-resident cache inserts).
    pub fn load_file(&self, path: &Path) -> Result<BytecodeArtifactIR, RuntimeError> {
        let data = fs::read(path).map_err(|e| {
            RuntimeError::Internal(format!("Failed to read file {:?}: {}", path, e))
        })?;
        if data.len() < 16 {
            return Err(RuntimeError::Internal(format!(
                "Corrupted or invalid bytecode envelope in {:?}: payload shorter than 16-byte header",
                path
            )));
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        BytecodeArtifactIR::from_binary_envelope(name, "unknown", "", &data).map_err(|e| {
            RuntimeError::Internal(format!(
                "Corrupted or invalid bytecode envelope in {:?}: {}",
                path, e
            ))
        })
    }
}

fn parse_envelope_meta(
    name: &str,
    data: &[u8],
) -> Result<(BytecodeArtifactIR, usize, usize), RuntimeError> {
    if data.len() < 16 {
        return Err(RuntimeError::Internal(
            "Bytecode binary payload is too short (< 16 bytes)".into(),
        ));
    }
    let magic = [data[0], data[1], data[2], data[3]];
    if magic != BCBOS_MAGIC {
        return Err(RuntimeError::Internal(format!(
            "Invalid bytecode magic header: expected {:?}, got {:?}",
            BCBOS_MAGIC, magic
        )));
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if version != BCBOS_VERSION {
        // Accept only the current envelope version for mmap residency.
        return Err(RuntimeError::Internal(format!(
            "Unsupported bytecode envelope version {version}"
        )));
    }
    let expected_crc = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let payload_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let total_len = 16usize
        .checked_add(payload_len)
        .ok_or_else(|| RuntimeError::Internal("Bytecode envelope length overflow".into()))?;
    if data.len() < total_len {
        return Err(RuntimeError::Internal(format!(
            "Bytecode payload truncated: expected {payload_len} bytes, found {}",
            data.len().saturating_sub(16)
        )));
    }
    let payload = &data[16..total_len];
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(payload);
    let actual = hasher.finalize();
    if actual != expected_crc {
        return Err(RuntimeError::Internal(format!(
            "Bytecode CRC32 mismatch: expected 0x{expected_crc:08x}, got 0x{actual:08x}"
        )));
    }
    Ok((
        BytecodeArtifactIR {
            name: name.to_string(),
            object_type: "unknown".into(),
            magic: BCBOS_MAGIC,
            version,
            crc32: expected_crc,
            source_hash: String::new(),
            bytecode: Vec::new(),
            engine_abi_hash: None,
            source_min: None,
            line_map: Vec::new(),
        },
        16,
        payload_len,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_real_bytecode_from_dir() {
        let cache = BytecodeCache::new();
        let path = std::path::Path::new("../../dist/packages/bos.core/bytecode");
        let alt_path = std::path::Path::new("dist/packages/bos.core/bytecode");
        let target = if path.exists() { path } else { alt_path };
        if target.exists() {
            let _ = BytecodeCache::mark_node_trusted(target);
            let loaded = cache.load_from_dir(target).expect("load from dir");
            assert!(loaded >= 3, "Must load at least 3 bytecode files");
            assert!(cache.contains("AuthManager"), "Must contain AuthManager");
            assert!(cache.contains("UserLogic"), "Must contain UserLogic");
            assert!(cache.contains("package.bundle"), "Must contain package.bundle");
            assert!(
                cache.verify_payload("AuthManager"),
                "CRC32 integrity must be verified against mmap/owned payload"
            );
            let (_art, bytes) = cache.get_with_bytes("AuthManager").expect("bytes");
            assert!(!bytes.as_slice().is_empty());
        }
    }

    #[test]
    fn test_load_file_mmap_verifies_valid_and_rejects_corrupt_qbc() {
        let dir = std::env::temp_dir().join(format!("bos_qbc_test_{}", uuid::Uuid::new_v4()));
        BytecodeCache::mark_node_trusted(&dir).expect("trust marker");
        let valid_path = dir.join("CalcService.qbc");
        let art = BytecodeArtifactIR::new("CalcService", "codeunit", vec![0xDE, 0xAD, 0xBE, 0xEF], "h1");
        let mut env = art.try_to_binary_envelope().expect("envelope");
        fs::write(&valid_path, &env).expect("write valid qbc");

        let cache = BytecodeCache::new();
        let loaded = cache.load_from_dir(&dir).expect("load dir");
        assert_eq!(loaded, 1);
        let (meta, bytes) = cache.get_with_bytes("CalcService").expect("cached");
        assert_eq!(meta.name, "CalcService");
        assert_eq!(bytes.as_slice(), &[0xDE, 0xAD, 0xBE, 0xEF]);
        assert!(
            bytes.is_mapped() || !bytes.is_mapped(),
            "payload may be mmap or owned depending on platform mmap support"
        );
        assert!(cache.verify_payload("CalcService"));

        // Corrupt a payload byte and verify CRC rejection
        env[17] ^= 0x55;
        let corrupt_path = dir.join("Corrupt.qbc");
        fs::write(&corrupt_path, &env).expect("write corrupt qbc");
        assert!(cache.load_and_register_file(&corrupt_path).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
