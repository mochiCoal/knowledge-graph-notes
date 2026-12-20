#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use age::secrecy::SecretString;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::models::cloud_backup::{CloudBackupEncryptionInfo, CloudBackupSnapshotMeta};

const BUFFER_BYTES: usize = 64 * 1024;
const WORK_ROOT_NAME: &str = "cloud-backup";
pub(crate) const PROGRESS_THROTTLE_BYTES: u64 = 256 * 1024;

pub(crate) const PASSPHRASE_REQUIRED_ERROR: &str =
    "PASSPHRASE_REQUIRED: 需要输入加密口令，请输入口令或启用「记住口令」";
pub(crate) const PASSPHRASE_INVALID_ERROR: &str =
    "PASSPHRASE_INVALID: 口令错误或快照已损坏";
pub(crate) const SNAPSHOT_CORRUPTED_ERROR: &str =
    "SNAPSHOT_CORRUPTED: 快照校验失败，请重新选择快照或检查上传完整性";
pub(crate) const ENCRYPTION_FAILED_ERROR: &str =
    "ENCRYPTION_FAILED: 快照加密失败，请检查磁盘空间与口令后重试";
pub(crate) const CANCELLED_ERROR: &str = "CANCELLED: 操作已取消";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CryptoProgress {
    pub processed_bytes: u64,
    pub total_bytes: u64,
}

pub(crate) fn is_cancelled_error(error: &str) -> bool {
    error.starts_with("CANCELLED:")
}

pub(crate) trait SnapshotCipher {
    fn encrypt(
        &self,
        input_path: &Path,
        cache_dir: &Path,
        passphrase: &str,
        cancel: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(CryptoProgress),
    ) -> Result<EncryptedSnapshotFile, String>;

    fn decrypt(
        &self,
        ciphertext_path: &Path,
        expected_sha256: &str,
        cache_dir: &Path,
        passphrase: &str,
        cancel: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(CryptoProgress),
    ) -> Result<DecryptedSnapshotFile, String>;
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AgePassphraseCipher;

#[derive(Debug)]
pub(crate) struct EncryptedSnapshotFile {
    work: CryptoWorkDir,
    path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
}

impl EncryptedSnapshotFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug)]
pub(crate) struct DecryptedSnapshotFile {
    work: CryptoWorkDir,
    path: PathBuf,
    pub size_bytes: u64,
}

impl DecryptedSnapshotFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug)]
struct CryptoWorkDir {
    run_dir: PathBuf,
}

impl CryptoWorkDir {
    fn create(cache_dir: &Path) -> std::io::Result<Self> {
        let work_root = cache_dir.join(WORK_ROOT_NAME);
        fs::create_dir_all(&work_root)?;
        let run_dir = work_root.join(format!("crypto-{}", Uuid::new_v4()));
        fs::create_dir(&run_dir)?;
        Ok(Self { run_dir })
    }
}

impl Drop for CryptoWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.run_dir);
    }
}

struct ProgressReporter<'a> {
    callback: &'a mut dyn FnMut(CryptoProgress),
    total_bytes: u64,
    throttle_bytes: u64,
    last_reported: Option<u64>,
}

impl<'a> ProgressReporter<'a> {
    fn new(
        callback: &'a mut dyn FnMut(CryptoProgress),
        total_bytes: u64,
        throttle_bytes: u64,
    ) -> Self {
        Self {
            callback,
            total_bytes,
            throttle_bytes: throttle_bytes.max(1),
            last_reported: None,
        }
    }

    fn report(&mut self, processed_bytes: u64) {
        let processed = processed_bytes.min(self.total_bytes);
        let should_emit = match self.last_reported {
            None => processed > 0 || self.total_bytes == 0,
            Some(last) => {
                processed == self.total_bytes
                    || processed.saturating_sub(last) >= self.throttle_bytes
            }
        };
        if should_emit {
            self.last_reported = Some(processed);
            (self.callback)(CryptoProgress {
                processed_bytes: processed,
                total_bytes: self.total_bytes,
            });
        }
    }

    fn finish(&mut self) {
        if self.last_reported != Some(self.total_bytes) {
            self.last_reported = Some(self.total_bytes);
            (self.callback)(CryptoProgress {
                processed_bytes: self.total_bytes,
                total_bytes: self.total_bytes,
            });
        }
    }
}

struct CountingReader<R> {
    inner: R,
    bytes_read: Arc<AtomicU64>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.bytes_read.fetch_add(read as u64, Ordering::SeqCst);
        Ok(read)
    }
}

struct AgeErrorTrackingReader<R> {
    inner: R,
    failed: Arc<AtomicBool>,
}

impl<R: Read> Read for AgeErrorTrackingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let result = self.inner.read(buf);
        if result.is_err() {
            self.failed.store(true, Ordering::SeqCst);
        }
        result
    }
}

enum FileHashError {
    Cancelled,
    Io(std::io::Error),
}

fn ensure_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.trim().is_empty() {
        return Err(PASSPHRASE_REQUIRED_ERROR.to_string());
    }
    Ok(())
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        return Err(CANCELLED_ERROR.to_string());
    }
    Ok(())
}

fn file_sha256(path: &Path, cancel: &dyn Fn() -> bool) -> Result<String, FileHashError> {
    let mut file = File::open(path).map_err(FileHashError::Io)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; BUFFER_BYTES];
    loop {
        if cancel() {
            return Err(FileHashError::Cancelled);
        }
        let read = file.read(&mut buffer).map_err(FileHashError::Io)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn map_hash_error_to_encryption(error: FileHashError) -> String {
    match error {
        FileHashError::Cancelled => CANCELLED_ERROR.to_string(),
        FileHashError::Io(_) => ENCRYPTION_FAILED_ERROR.to_string(),
    }
}

fn map_hash_error_to_corrupted(error: FileHashError) -> String {
    match error {
        FileHashError::Cancelled => CANCELLED_ERROR.to_string(),
        FileHashError::Io(_) => SNAPSHOT_CORRUPTED_ERROR.to_string(),
    }
}

impl SnapshotCipher for AgePassphraseCipher {
    fn encrypt(
        &self,
        input_path: &Path,
        cache_dir: &Path,
        passphrase: &str,
        cancel: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(CryptoProgress),
    ) -> Result<EncryptedSnapshotFile, String> {
        ensure_passphrase(passphrase)?;
        check_cancel(cancel)?;

        let total_bytes = fs::metadata(input_path)
            .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?
            .len();
        let work = CryptoWorkDir::create(cache_dir)
            .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
        let partial_path = work.run_dir.join("snapshot.db.age.partial");
        let final_path = work.run_dir.join("snapshot.db.age");
        let mut reporter = ProgressReporter::new(on_progress, total_bytes, PROGRESS_THROTTLE_BYTES);

        {
            let input_file = File::open(input_path)
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            let mut reader = BufReader::with_capacity(BUFFER_BYTES, input_file);

            check_cancel(cancel)?;
            let encryptor = age::Encryptor::with_user_passphrase(SecretString::from(
                passphrase.to_owned(),
            ));
            check_cancel(cancel)?;

            let output_file = File::create(&partial_path)
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            let buffered = BufWriter::with_capacity(BUFFER_BYTES, output_file);
            let age_writer = encryptor
                .wrap_output(buffered)
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            let mut gzip = GzEncoder::new(age_writer, Compression::default());

            let mut buffer = [0_u8; BUFFER_BYTES];
            let mut processed = 0_u64;
            loop {
                check_cancel(cancel)?;
                let read = reader
                    .read(&mut buffer)
                    .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
                if read == 0 {
                    break;
                }
                check_cancel(cancel)?;
                gzip.write_all(&buffer[..read])
                    .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
                processed += read as u64;
                reporter.report(processed);
            }

            check_cancel(cancel)?;
            let age_writer = gzip
                .finish()
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            check_cancel(cancel)?;
            let mut buffered = age_writer
                .finish()
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            buffered
                .flush()
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            let output_file = buffered
                .into_inner()
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
            output_file
                .sync_all()
                .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
        }

        check_cancel(cancel)?;
        let sha256 =
            file_sha256(&partial_path, cancel).map_err(map_hash_error_to_encryption)?;
        check_cancel(cancel)?;
        let size_bytes = fs::metadata(&partial_path)
            .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?
            .len();
        fs::rename(&partial_path, &final_path)
            .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
        reporter.finish();

        Ok(EncryptedSnapshotFile {
            work,
            path: final_path,
            size_bytes,
            sha256,
        })
    }

    fn decrypt(
        &self,
        ciphertext_path: &Path,
        expected_sha256: &str,
        cache_dir: &Path,
        passphrase: &str,
        cancel: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(CryptoProgress),
    ) -> Result<DecryptedSnapshotFile, String> {
        ensure_passphrase(passphrase)?;
        check_cancel(cancel)?;

        let total_bytes = fs::metadata(ciphertext_path)
            .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?
            .len();
        let actual_sha256 =
            file_sha256(ciphertext_path, cancel).map_err(map_hash_error_to_corrupted)?;
        let expected = expected_sha256.trim();
        if expected.is_empty() || !actual_sha256.eq_ignore_ascii_case(expected) {
            return Err(SNAPSHOT_CORRUPTED_ERROR.to_string());
        }
        check_cancel(cancel)?;

        let work = CryptoWorkDir::create(cache_dir)
            .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
        let partial_path = work.run_dir.join("snapshot.db.partial");
        let final_path = work.run_dir.join("snapshot.db");
        let mut reporter = ProgressReporter::new(on_progress, total_bytes, PROGRESS_THROTTLE_BYTES);

        let written: u64;
        {
            let file = File::open(ciphertext_path)
                .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
            let counter = Arc::new(AtomicU64::new(0));
            let counting = CountingReader {
                inner: file,
                bytes_read: Arc::clone(&counter),
            };
            let buffered = BufReader::with_capacity(BUFFER_BYTES, counting);
            let decryptor = age::Decryptor::new(buffered)
                .map_err(|_| PASSPHRASE_INVALID_ERROR.to_string())?;
            let identity =
                age::scrypt::Identity::new(SecretString::from(passphrase.to_owned()));
            let age_reader = decryptor
                .decrypt(std::iter::once(&identity as &dyn age::Identity))
                .map_err(|_| PASSPHRASE_INVALID_ERROR.to_string())?;

            let age_failed = Arc::new(AtomicBool::new(false));
            let tracked = AgeErrorTrackingReader {
                inner: age_reader,
                failed: Arc::clone(&age_failed),
            };
            let mut gzip = GzDecoder::new(tracked);

            let output_file = File::create(&partial_path)
                .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
            let mut output = BufWriter::with_capacity(BUFFER_BYTES, output_file);
            let mut buffer = [0_u8; BUFFER_BYTES];
            let mut total_written = 0_u64;

            loop {
                check_cancel(cancel)?;
                let read = match gzip.read(&mut buffer) {
                    Ok(read) => read,
                    Err(_) => {
                        if age_failed.load(Ordering::SeqCst) {
                            return Err(PASSPHRASE_INVALID_ERROR.to_string());
                        }
                        return Err(SNAPSHOT_CORRUPTED_ERROR.to_string());
                    }
                };
                if read == 0 {
                    break;
                }
                check_cancel(cancel)?;
                output
                    .write_all(&buffer[..read])
                    .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
                total_written += read as u64;
                reporter.report(counter.load(Ordering::SeqCst));
            }

            check_cancel(cancel)?;
            output
                .flush()
                .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
            let output_file = output
                .into_inner()
                .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
            output_file
                .sync_all()
                .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
            drop(output_file);
            written = total_written;
        }

        check_cancel(cancel)?;
        fs::rename(&partial_path, &final_path)
            .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
        reporter.finish();

        Ok(DecryptedSnapshotFile {
            work,
            path: final_path,
            size_bytes: written,
        })
    }
}

pub(crate) fn encrypt_snapshot(
    snapshot_path: &Path,
    meta: &mut CloudBackupSnapshotMeta,
    cache_dir: &Path,
    passphrase: &str,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(CryptoProgress),
) -> Result<EncryptedSnapshotFile, String> {
    let encrypted = AgePassphraseCipher.encrypt(
        snapshot_path,
        cache_dir,
        passphrase,
        cancel,
        on_progress,
    )?;
    let size_bytes = i64::try_from(encrypted.size_bytes)
        .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
    meta.sha256 = encrypted.sha256.clone();
    meta.size_bytes = size_bytes;
    meta.encryption = CloudBackupEncryptionInfo::default();
    Ok(encrypted)
}

pub(crate) fn decrypt_snapshot(
    ciphertext_path: &Path,
    expected_sha256: &str,
    cache_dir: &Path,
    passphrase: &str,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(CryptoProgress),
) -> Result<DecryptedSnapshotFile, String> {
    AgePassphraseCipher.decrypt(
        ciphertext_path,
        expected_sha256,
        cache_dir,
        passphrase,
        cancel,
        on_progress,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::cloud_backup::{CloudBackupCounts, CloudBackupSnapshotMeta};
    use std::sync::Mutex;
    use tempfile::TempDir;

    static TEST_CRYPTO_LOCK: Mutex<()> = Mutex::new(());

    const TEST_PASSPHRASE: &str = "correct-horse-battery-2026!";
    const WRONG_PASSPHRASE: &str = "wrong-horse-battery-2026!";

    struct TestEnv {
        _dir: TempDir,
        root: PathBuf,
        cache: PathBuf,
        work_root: PathBuf,
        input: PathBuf,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl TestEnv {
        fn new() -> Self {
            let lock = TEST_CRYPTO_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let dir = tempfile::tempdir().expect("create temp dir");
            let root = dir.path().to_path_buf();
            let cache = root.join("cache");
            let work_root = cache.join(WORK_ROOT_NAME);
            let input = root.join("snapshot.db");
            Self {
                _dir: dir,
                root,
                cache,
                work_root,
                input,
                _lock: lock,
            }
        }

        fn work_entries(&self) -> usize {
            match fs::read_dir(&self.work_root) {
                Ok(entries) => entries.count(),
                Err(_) => 0,
            }
        }

        fn plaintext_files(&self) -> Vec<PathBuf> {
            fn visit(dir: &Path, found: &mut Vec<PathBuf>) {
                let Ok(entries) = fs::read_dir(dir) else {
                    return;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        visit(&path, found);
                    } else if path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.ends_with(".db"))
                    {
                        found.push(path);
                    }
                }
            }
            let mut found = Vec::new();
            visit(&self.work_root, &mut found);
            found
        }
    }

    fn sample_meta() -> CloudBackupSnapshotMeta {
        CloudBackupSnapshotMeta {
            format: 1,
            id: Uuid::new_v4().to_string(),
            file: "snapshots/test.db.age".to_string(),
            size_bytes: 0,
            sha256: String::new(),
            content_fingerprint: "fingerprint-1".to_string(),
            created_at: "2026-12-17T00:00:00Z".to_string(),
            app_version: "0.1.0".to_string(),
            schema_version: 4,
            device_id: "device-1".to_string(),
            device_label: "测试设备".to_string(),
            counts: CloudBackupCounts::default(),
            encryption: CloudBackupEncryptionInfo::default(),
            rag_index_included: None,
            size_warning: None,
        }
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        format!("{:x}", hasher.finalize())
    }

    fn encrypt_for_test(env: &TestEnv, bytes: &[u8], passphrase: &str) -> (CloudBackupSnapshotMeta, EncryptedSnapshotFile) {
        fs::write(&env.input, bytes).expect("write input snapshot");
        let mut meta = sample_meta();
        let encrypted = encrypt_snapshot(
            &env.input,
            &mut meta,
            &env.cache,
            passphrase,
            &|| false,
            &mut |_| {},
        )
        .expect("encrypt snapshot");
        (meta, encrypted)
    }

    fn decrypt_error(env: &TestEnv, path: &Path, expected_sha: &str, passphrase: &str) -> String {
        decrypt_snapshot(
            path,
            expected_sha,
            &env.cache,
            passphrase,
            &|| false,
            &mut |_| {},
        )
        .expect_err("decrypt should fail")
    }

    #[test]
    fn progress_reporter_throttles_by_bytes_and_finishes_at_total() {
        let mut events = Vec::new();
        let mut collect = |progress| events.push(progress);
        {
            let mut reporter =
                ProgressReporter::new(&mut collect, 10_000, 1_000);
            reporter.report(0);
            reporter.report(64);
            for step in 1..=150 {
                reporter.report(step * 64);
            }
            reporter.report(10_000);
            reporter.finish();
        }
        assert!(events.len() >= 2);
        assert!(events.len() <= 2 + 10_000 / 1_000);
        assert_eq!(events.first().unwrap().processed_bytes, 64);
        assert_eq!(events.last().unwrap().processed_bytes, 10_000);
        assert_eq!(events.last().unwrap().total_bytes, 10_000);
        assert!(events.windows(2).all(|pair| {
            pair[0].processed_bytes <= pair[1].processed_bytes
                && pair[0].total_bytes == pair[1].total_bytes
        }));
        for pair in events.windows(2) {
            let delta = pair[1].processed_bytes - pair[0].processed_bytes;
            assert!(
                delta >= 1_000 || pair[1].processed_bytes == 10_000,
                "progress callbacks must be throttled"
            );
        }
    }

    #[test]
    fn roundtrip_encrypts_meta_and_cleans_temp_files() {
        let env = TestEnv::new();
        let plaintext = b"SQLite-like business payload\0".repeat(400);
        fs::write(&env.input, &plaintext).expect("write input");
        let original_database = env.root.join("current.db");
        fs::write(&original_database, b"current database must stay untouched").expect("write current db");
        let mut meta = sample_meta();

        let mut encrypt_progress = Vec::new();
        let encrypted = encrypt_snapshot(
            &env.input,
            &mut meta,
            &env.cache,
            TEST_PASSPHRASE,
            &|| false,
            &mut |progress| encrypt_progress.push(progress),
        )
        .expect("encrypt snapshot");

        assert!(encrypted.path().exists());
        assert_eq!(env.work_entries(), 1);
        let ciphertext = fs::read(encrypted.path()).expect("read ciphertext");
        assert!(ciphertext.starts_with(b"age-encryption.org/v1\n"));
        assert_eq!(meta.sha256, encrypted.sha256);
        assert_eq!(meta.sha256, sha256_hex(&ciphertext));
        assert_eq!(meta.size_bytes as u64, ciphertext.len() as u64);
        assert_eq!(meta.size_bytes, encrypted.size_bytes as i64);
        assert_eq!(meta.encryption.alg, "age-passphrase");
        assert_eq!(meta.encryption.compression, "gzip");
        assert!(!ciphertext.windows(TEST_PASSPHRASE.len()).any(|w| w == TEST_PASSPHRASE.as_bytes()));
        assert!(!ciphertext.windows(b"SQLite-like business payload".len()).any(|w| w == b"SQLite-like business payload"));
        let meta_json = serde_json::to_string(&meta).expect("serialize meta");
        assert!(!meta_json.contains(TEST_PASSPHRASE));
        assert!(!encrypt_progress.is_empty());
        assert_eq!(encrypt_progress.last().unwrap().processed_bytes, plaintext.len() as u64);
        assert_eq!(encrypt_progress.last().unwrap().total_bytes, plaintext.len() as u64);

        let mut decrypt_progress = Vec::new();
        let decrypted = decrypt_snapshot(
            encrypted.path(),
            &meta.sha256,
            &env.cache,
            TEST_PASSPHRASE,
            &|| false,
            &mut |progress| decrypt_progress.push(progress),
        )
        .expect("decrypt snapshot");
        assert_eq!(env.work_entries(), 2);
        assert_eq!(decrypted.size_bytes, plaintext.len() as u64);
        assert!(decrypted.path().file_name().and_then(|name| name.to_str()) == Some("snapshot.db"));
        assert_eq!(fs::read(decrypted.path()).expect("read decrypted"), plaintext);
        assert!(!decrypt_progress.is_empty());
        assert_eq!(decrypt_progress.last().unwrap().processed_bytes, ciphertext.len() as u64);
        assert_eq!(decrypt_progress.last().unwrap().total_bytes, ciphertext.len() as u64);
        assert_eq!(
            fs::read(&original_database).expect("read current db"),
            b"current database must stay untouched"
        );

        drop(decrypted);
        assert_eq!(env.work_entries(), 1);
        assert!(env.plaintext_files().is_empty());
        drop(encrypted);
        assert_eq!(env.work_entries(), 0);
        assert_eq!(fs::read(&env.input).expect("read input"), plaintext);
    }

    #[test]
    fn wrong_passphrase_and_tampered_or_truncated_ciphertext_are_rejected_without_residue() {
        let env = TestEnv::new();
        let plaintext = b"confidential snapshot contents ".repeat(64);
        let (meta, encrypted) = encrypt_for_test(&env, &plaintext, TEST_PASSPHRASE);
        let ciphertext = fs::read(encrypted.path()).expect("read ciphertext");
        let expected_entries = 1;

        let wrong_error = decrypt_error(&env, encrypted.path(), &meta.sha256, WRONG_PASSPHRASE);
        assert!(wrong_error.starts_with("PASSPHRASE_INVALID:"));
        assert!(wrong_error.contains("口令错误或快照已损坏"));
        assert!(!wrong_error.contains(TEST_PASSPHRASE));
        assert!(!wrong_error.contains(WRONG_PASSPHRASE));
        assert_eq!(env.work_entries(), expected_entries);
        assert!(env.plaintext_files().is_empty());

        let mut tampered = ciphertext.clone();
        let tamper_index = tampered.len() - 3;
        tampered[tamper_index] ^= 0x40;
        let tampered_path = env.root.join("tampered.db.age");
        fs::write(&tampered_path, &tampered).expect("write tampered");
        let tampered_error = decrypt_error(&env, &tampered_path, &sha256_hex(&tampered), TEST_PASSPHRASE);
        assert!(tampered_error.starts_with("PASSPHRASE_INVALID:"));
        assert_eq!(env.work_entries(), expected_entries);
        assert!(env.plaintext_files().is_empty());

        let tampered_hash_error = decrypt_error(&env, &tampered_path, &meta.sha256, TEST_PASSPHRASE);
        assert!(tampered_hash_error.starts_with("SNAPSHOT_CORRUPTED:"));
        assert_eq!(env.work_entries(), expected_entries);
        assert!(env.plaintext_files().is_empty());

        let truncated = &ciphertext[..ciphertext.len() - 24];
        let truncated_path = env.root.join("truncated.db.age");
        fs::write(&truncated_path, truncated).expect("write truncated");
        let truncated_error = decrypt_error(&env, &truncated_path, &sha256_hex(truncated), TEST_PASSPHRASE);
        assert!(truncated_error.starts_with("PASSPHRASE_INVALID:"));
        assert_eq!(env.work_entries(), expected_entries);
        assert!(env.plaintext_files().is_empty());

        let truncated_hash_error = decrypt_error(&env, &truncated_path, &meta.sha256, TEST_PASSPHRASE);
        assert!(truncated_hash_error.starts_with("SNAPSHOT_CORRUPTED:"));
        assert_eq!(env.work_entries(), expected_entries);
        assert!(env.plaintext_files().is_empty());

        drop(encrypted);
        assert_eq!(env.work_entries(), 0);
    }

    #[test]
    fn hash_mismatch_and_corrupted_payload_after_authentication_are_snapshot_corrupted() {
        let env = TestEnv::new();
        let (_meta, encrypted) = encrypt_for_test(&env, b"hash check payload", TEST_PASSPHRASE);

        let mismatch_error = decrypt_error(&env, encrypted.path(), &"0".repeat(64), TEST_PASSPHRASE);
        assert!(mismatch_error.starts_with("SNAPSHOT_CORRUPTED:"));
        assert!(!mismatch_error.contains(TEST_PASSPHRASE));
        assert_eq!(env.work_entries(), 1);
        assert!(env.plaintext_files().is_empty());

        let empty_hash_error = decrypt_error(&env, encrypted.path(), "   ", TEST_PASSPHRASE);
        assert!(empty_hash_error.starts_with("SNAPSHOT_CORRUPTED:"));
        assert_eq!(env.work_entries(), 1);
        assert!(env.plaintext_files().is_empty());
        drop(encrypted);
        assert_eq!(env.work_entries(), 0);

        let mut age_ciphertext = Vec::new();
        {
            let encryptor = age::Encryptor::with_user_passphrase(SecretString::from(
                TEST_PASSPHRASE.to_owned(),
            ));
            let mut writer = encryptor
                .wrap_output(&mut age_ciphertext)
                .expect("wrap age output");
            writer
                .write_all(b"authenticated but not gzip data")
                .expect("write age payload");
            writer.finish().expect("finish age output");
        }
        let bad_gzip_path = env.root.join("bad-gzip.db.age");
        fs::write(&bad_gzip_path, &age_ciphertext).expect("write auth non-gzip");
        let bad_gzip_error = decrypt_error(
            &env,
            &bad_gzip_path,
            &sha256_hex(&age_ciphertext),
            TEST_PASSPHRASE,
        );
        assert!(bad_gzip_error.starts_with("SNAPSHOT_CORRUPTED:"));
        assert_eq!(env.work_entries(), 0);
        assert!(env.plaintext_files().is_empty());
    }

    #[test]
    fn empty_file_roundtrips() {
        let env = TestEnv::new();
        let (meta, encrypted) = encrypt_for_test(&env, b"", TEST_PASSPHRASE);
        let ciphertext = fs::read(encrypted.path()).expect("read ciphertext");
        assert!(!ciphertext.is_empty());
        assert_eq!(meta.sha256, sha256_hex(&ciphertext));
        assert_eq!(meta.size_bytes, ciphertext.len() as i64);

        let decrypted = decrypt_snapshot(
            encrypted.path(),
            &meta.sha256,
            &env.cache,
            TEST_PASSPHRASE,
            &|| false,
            &mut |_| {},
        )
        .expect("decrypt empty snapshot");
        assert_eq!(decrypted.size_bytes, 0);
        assert_eq!(fs::read(decrypted.path()).expect("read decrypted"), Vec::<u8>::new());
        assert_eq!(env.work_entries(), 2);
        drop(decrypted);
        drop(encrypted);
        assert_eq!(env.work_entries(), 0);
    }

    #[test]
    fn rejects_empty_passphrase_and_pre_cancelled_requests_without_temp_files() {
        let env = TestEnv::new();
        let mut meta = sample_meta();
        fs::write(&env.input, b"payload").expect("write input");

        let empty_passphrase_error = encrypt_snapshot(
            &env.input,
            &mut meta,
            &env.cache,
            "   ",
            &|| false,
            &mut |_| {},
        )
        .expect_err("empty passphrase must fail");
        assert!(empty_passphrase_error.starts_with("PASSPHRASE_REQUIRED:"));
        assert_eq!(env.work_entries(), 0);
        assert!(meta.sha256.is_empty());

        let cancelled = encrypt_snapshot(
            &env.input,
            &mut meta,
            &env.cache,
            TEST_PASSPHRASE,
            &|| true,
            &mut |_| {},
        )
        .expect_err("pre-cancelled encrypt must fail");
        assert!(is_cancelled_error(&cancelled));
        assert_eq!(env.work_entries(), 0);

        let cancelled = decrypt_snapshot(
            &env.input,
            "deadbeef",
            &env.cache,
            TEST_PASSPHRASE,
            &|| true,
            &mut |_| {},
        )
        .expect_err("pre-cancelled decrypt must fail");
        assert!(is_cancelled_error(&cancelled));
        assert_eq!(env.work_entries(), 0);
        assert!(env.plaintext_files().is_empty());
    }

    #[test]
    fn large_file_roundtrips_with_throttled_progress_and_cleans_cancelled_partials() {
        let env = TestEnv::new();
        let total = (2 * 1024 * 1024 + 12_345) as u64;
        let mut expected_hasher = Sha256::new();
        {
            let mut file = BufWriter::new(File::create(&env.input).expect("create large input"));
            let mut state = 0x9e37_79b9_7f4a_7c15_u64;
            let mut remaining = total;
            let mut chunk = [0_u8; 8192];
            while remaining > 0 {
                let take = remaining.min(chunk.len() as u64) as usize;
                for byte in &mut chunk[..take] {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    *byte = (state >> 24) as u8;
                }
                file.write_all(&chunk[..take]).expect("write random chunk");
                expected_hasher.update(&chunk[..take]);
                remaining -= take as u64;
            }
            file.flush().expect("flush large input");
        }
        let expected_input_sha = format!("{:x}", expected_hasher.finalize());

        let mut encrypt_progress = Vec::new();
        let mut meta = sample_meta();
        let encrypted = encrypt_snapshot(
            &env.input,
            &mut meta,
            &env.cache,
            TEST_PASSPHRASE,
            &|| false,
            &mut |progress| encrypt_progress.push(progress),
        )
        .expect("encrypt large snapshot");
        assert!(encrypted.size_bytes >= total);
        assert_eq!(encrypt_progress.last().unwrap().processed_bytes, total);
        assert_eq!(encrypt_progress.last().unwrap().total_bytes, total);
        assert!(encrypt_progress.len() >= 2);
        assert!(
            encrypt_progress.len() as u64
                <= total / PROGRESS_THROTTLE_BYTES + 3,
            "encryption progress should be throttled by bytes, got {} events",
            encrypt_progress.len()
        );
        assert!(encrypt_progress
            .windows(2)
            .all(|pair| pair[0].processed_bytes < pair[1].processed_bytes));

        let mut decrypt_progress = Vec::new();
        let decrypted = decrypt_snapshot(
            encrypted.path(),
            &meta.sha256,
            &env.cache,
            TEST_PASSPHRASE,
            &|| false,
            &mut |progress| decrypt_progress.push(progress),
        )
        .expect("decrypt large snapshot");
        assert_eq!(decrypted.size_bytes, total);
        let mut output_hasher = Sha256::new();
        let mut output_reader = BufReader::new(File::open(decrypted.path()).expect("open decrypted"));
        let mut buffer = [0_u8; BUFFER_BYTES];
        loop {
            let read = output_reader.read(&mut buffer).expect("read decrypted");
            if read == 0 {
                break;
            }
            output_hasher.update(&buffer[..read]);
        }
        assert_eq!(format!("{:x}", output_hasher.finalize()), expected_input_sha);
        assert_eq!(decrypt_progress.last().unwrap().processed_bytes, encrypted.size_bytes);
        assert_eq!(decrypt_progress.last().unwrap().total_bytes, encrypted.size_bytes);
        assert!(decrypt_progress.len() >= 2);
        assert!(
            decrypt_progress.len() as u64
                <= encrypted.size_bytes / PROGRESS_THROTTLE_BYTES + 4,
            "decryption progress should be throttled by bytes, got {} events",
            decrypt_progress.len()
        );
        assert!(decrypt_progress
            .windows(2)
            .all(|pair| pair[0].processed_bytes <= pair[1].processed_bytes));
        drop(decrypted);
        assert_eq!(env.work_entries(), 1);

        let cancel_flag = AtomicBool::new(false);
        let mut cancel_progress = Vec::new();
        let cancel_error = decrypt_snapshot(
            encrypted.path(),
            &meta.sha256,
            &env.cache,
            TEST_PASSPHRASE,
            &|| cancel_flag.load(Ordering::SeqCst),
            &mut |progress| {
                cancel_progress.push(progress);
                if progress.processed_bytes > 0 {
                    cancel_flag.store(true, Ordering::SeqCst);
                }
            },
        )
        .expect_err("cancelled decrypt must fail");
        assert!(cancel_progress.len() <= 1);
        assert!(is_cancelled_error(&cancel_error));
        assert_eq!(env.work_entries(), 1);
        assert!(env.plaintext_files().is_empty());
        drop(encrypted);
        assert_eq!(env.work_entries(), 0);

        let encrypt_cancel_flag = AtomicBool::new(false);
        let cancel_error = encrypt_snapshot(
            &env.input,
            &mut sample_meta(),
            &env.cache,
            TEST_PASSPHRASE,
            &|| encrypt_cancel_flag.load(Ordering::SeqCst),
            &mut |progress| {
                if progress.processed_bytes > 0 {
                    encrypt_cancel_flag.store(true, Ordering::SeqCst);
                }
            },
        )
        .expect_err("cancelled encrypt must fail");
        assert!(is_cancelled_error(&cancel_error));
        assert_eq!(env.work_entries(), 0);
        assert!(env.plaintext_files().is_empty());
    }
}
