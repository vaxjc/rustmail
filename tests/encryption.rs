//! Encryption at rest: secrets (and migration of old plaintext ones), segment-encrypted blobs with
//! range reads, tamper detection, wrong key, key rotation, resumable blob
//! migration, S3 stores only ciphertext (in-process fake S3 server), encrypted backups,
//! safe startup and CLI (`rustmail`/`rustmail-cli` as subprocesses), and no plaintext marker in the DB or
//! in the blob directory after migrating.

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method as HMethod, StatusCode, Uri},
    response::Response,
};
use rustmail::{
    blob::{
        self, BlobStore, FsBlobStore,
        s3::{S3BlobStore, S3Config},
    },
    crypto::{
        self, EncryptedBlobStore, backup,
        kek::{KekProvider, KeySource, LocalKek},
        keys::{KeyError, Keyring, MasterKey},
        migrate, secret,
        stream::{HEADER_LEN, SEG},
    },
    db::{self, Db},
    drive::{Drive, Kind, storage},
    settings, users,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock},
};

const MARCADOR: &str = "MARCADOR-SECRETO-7f3a9c";

/// The process's master key (settings encrypt with the installed key). One for the whole binary.
fn master() -> Arc<MasterKey> {
    static M: OnceLock<Arc<MasterKey>> = OnceLock::new();
    M.get_or_init(|| {
        let m = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
        crypto::install(m.clone());
        m
    })
    .clone()
}

fn other_master() -> Arc<MasterKey> {
    MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)))
}

/// Throwaway PostgreSQL database (see `rustmail::db::testing`).
async fn new_db() -> db::testing::TestDb {
    db::testing::new().await
}

/// Temporary directory plus the test database that goes with it (both removed on drop).
struct TestDir {
    dir: tempfile::TempDir,
    tdb: db::testing::TestDb,
}

impl TestDir {
    fn path(&self) -> &Path {
        self.dir.path()
    }
}

async fn setup() -> (TestDir, Db, Keyring) {
    let tdb = new_db().await;
    let db = tdb.pool.clone();
    let dir = TestDir { dir: tempfile::tempdir().unwrap(), tdb };
    let kr = Keyring::open(&db, master()).await.unwrap();
    (dir, db, kr)
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

async fn read(store: &dyn BlobStore, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<Vec<u8>> {
    blob::collect(store.open(key, range).await?, 64 * 1024 * 1024).await
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(files(&p)) } else { out.push(p) }
        }
    }
    out
}

// ---------- Secrets ----------

#[tokio::test]
async fn secrets_roundtrip_and_legacy_plaintext_migration() {
    let (_dir, db, kr) = setup().await;
    // Old plaintext values, as left by a version without encryption.
    let relay = serde_json::json!({"host": "email-smtp.eu-west-1.amazonaws.com", "port": 587, "username": "AKIA", "password": MARCADOR, "security": "starttls"});
    sqlx::query("INSERT INTO settings (key, value) VALUES ('relay', $1)").bind(relay.to_string()).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('privacy_ip_retention_days', '30')").execute(&db).await.unwrap();
    let u = users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    rustmail::security::totp_start(&db, &u.id).await.unwrap();
    sqlx::query("UPDATE user_security SET totp_secret = 'JBSWY3DPEHPK3PXP', totp_pending = NULL WHERE user_id = $1")
        .bind(&u.id)
        .execute(&db)
        .await
        .unwrap();
    let ai_user = serde_json::json!({"own": {"kind": "anthropic", "api_key": MARCADOR}});
    sqlx::query("INSERT INTO ai_user_settings (user_id, config, updated_at) VALUES ($1, $2, 0)")
        .bind(&u.id)
        .bind(ai_user.to_string())
        .execute(&db)
        .await
        .unwrap();

    // They read the same before migrating.
    assert_eq!(settings::relay(&db).await.unwrap().unwrap().password, MARCADOR);

    let n = migrate::migrate_secrets(&kr).await.unwrap();
    assert_eq!(n, 3, "relay, TOTP and the user's AI settings");
    assert_eq!(migrate::migrate_secrets(&kr).await.unwrap(), 0, "idempotente");
    assert_eq!(migrate::plaintext_secrets(&db).await.unwrap(), 0);

    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'relay'").fetch_one(&db).await.unwrap();
    assert!(raw.starts_with("\"enc:v1:") && !raw.contains(MARCADOR), "{raw}");
    let plain_setting: String =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'privacy_ip_retention_days'").fetch_one(&db).await.unwrap();
    assert_eq!(plain_setting, "30", "non-sensitive settings aren't touched");
    assert_eq!(settings::relay(&db).await.unwrap().unwrap().password, MARCADOR);
    let totp: String =
        sqlx::query_scalar("SELECT totp_secret FROM user_security WHERE user_id = $1").bind(&u.id).fetch_one(&db).await.unwrap();
    assert!(secret::is_sealed(&totp));
    assert_eq!(secret::open_with(&kr, &rustmail::security::totp_purpose(&u.id), &totp).await.unwrap(), "JBSWY3DPEHPK3PXP");
    // A secret isn't valid for another purpose, nor when tampered with.
    assert!(secret::open_with(&kr, "totp:otro-usuario", &totp).await.is_err());
    let mut bad = totp.clone();
    let last = bad.pop().unwrap();
    bad.push(if last == 'A' { 'B' } else { 'A' });
    assert!(secret::open_with(&kr, &rustmail::security::totp_purpose(&u.id), &bad).await.is_err());
    let cfg: String =
        sqlx::query_scalar("SELECT config FROM ai_user_settings WHERE user_id = $1").bind(&u.id).fetch_one(&db).await.unwrap();
    assert!(secret::is_sealed(&cfg) && !cfg.contains(MARCADOR));
    let back = rustmail::ai::load_user(&db, &u.id).await.unwrap();
    assert!(serde_json::to_string(&back).unwrap().contains(MARCADOR));

    // New data is stored encrypted directly.
    settings::set(&db, "cloudflare", &serde_json::json!({"token": MARCADOR, "worker_name": "rustmail"})).await.unwrap();
    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'cloudflare'").fetch_one(&db).await.unwrap();
    assert!(raw.starts_with("\"enc:v1:"));
    let s = settings::inbound_secret(&db).await.unwrap();
    assert_eq!(s.len(), 64);
    assert_eq!(settings::inbound_secret(&db).await.unwrap(), s);
    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'inbound_secret'").fetch_one(&db).await.unwrap();
    assert!(raw.starts_with("\"enc:v1:") && !raw.contains(&s));
}

// ---------- Blobs ----------

#[tokio::test]
async fn blob_roundtrip_range_reads_at_segment_boundaries() {
    let (dir, _db, kr) = setup().await;
    let root = dir.path().join("blobs");
    let store = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&root)), kr);
    let len = 3 * SEG + 100;
    let mut data = pattern(len);
    data[10..10 + MARCADOR.len()].copy_from_slice(MARCADOR.as_bytes());
    let s = store.put_stream("drive", blob::once(data.clone()), len as u64).await.unwrap();
    assert_eq!(s.size, len as u64);
    assert_ne!(s.sha256, hex::encode(Sha256::digest(&data)), "the hash isn't the SHA-256 of the plaintext");
    assert_eq!(
        store.put_stream("drive", blob::once(data.clone()), len as u64).await.unwrap().sha256,
        s.sha256,
        "mismo contenido → mismo HMAC"
    );

    let raw = std::fs::read(root.join(&s.key)).unwrap();
    assert!(raw.starts_with(b"ORBENC01") && !contains(&raw, MARCADOR.as_bytes()));
    assert_eq!(raw.len() as u64, crypto::stream::ciphertext_len(len as u64));
    assert_eq!(read(store.as_ref(), &s.key, None).await.unwrap(), data);
    assert_eq!(store.get(&s.key).await.unwrap(), data);

    let l = len as u64;
    let seg = SEG as u64;
    for (a, b) in [
        (0, 0),
        (seg - 1, seg),
        (seg, 2 * seg - 1),
        (seg - 1, seg - 1),
        (2 * seg, 2 * seg),
        (5, 3 * seg + 3),
        (3 * seg - 5, l + 100),
        (l - 1, l - 1),
        (0, l - 1),
    ] {
        let want = &data[a as usize..=(b.min(l - 1)) as usize];
        assert_eq!(read(store.as_ref(), &s.key, Some((a, b))).await.unwrap(), want, "rango {a}-{b}");
    }
    assert!(read(store.as_ref(), &s.key, Some((l + 10, l + 20))).await.unwrap().is_empty());

    // Sizes exactly at the segment boundary, and empty (in-memory put).
    for n in [0, 1, SEG - 1, SEG, SEG + 1, 2 * SEG] {
        let d = pattern(n);
        let k = store.put(&d).await.unwrap();
        assert_eq!(store.get(&k).await.unwrap(), d, "n={n}");
        assert_eq!(read(store.as_ref(), &k, None).await.unwrap(), d, "n={n}");
        if n > 0 {
            assert_eq!(read(store.as_ref(), &k, Some((n as u64 - 1, n as u64 - 1))).await.unwrap(), &d[n - 1..]);
        }
    }

    // Size limit on the plaintext: nothing is left stored.
    let before = files(&root).len();
    let err = store.put_stream("drive", blob::once(pattern(SEG + 1)), SEG as u64).await.unwrap_err();
    assert!(err.downcast_ref::<blob::TooLarge>().is_some(), "{err}");
    assert_eq!(files(&root).len(), before);
}

#[tokio::test]
async fn tamper_and_truncation_are_detected() {
    let (dir, _db, kr) = setup().await;
    let root = dir.path().join("blobs");
    let store = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&root)), kr);
    let data = pattern(3 * SEG + 7);
    let s = store.put_stream("drive", blob::once(data.clone()), u64::MAX).await.unwrap();
    let path = root.join(&s.key);
    let orig = std::fs::read(&path).unwrap();

    // A byte changed in the second segment: reading it fails, the first one is still readable.
    let mut t = orig.clone();
    t[HEADER_LEN + (SEG + 16) + 100] ^= 1;
    std::fs::write(&path, &t).unwrap();
    assert!(read(store.as_ref(), &s.key, None).await.is_err());
    assert!(store.get(&s.key).await.is_err());
    assert_eq!(read(store.as_ref(), &s.key, Some((0, 99))).await.unwrap(), &data[..100]);
    assert!(read(store.as_ref(), &s.key, Some((SEG as u64, SEG as u64 + 10))).await.is_err());

    // Truncated exactly at a segment boundary (without the last one): detected.
    std::fs::write(&path, &orig[..HEADER_LEN + 2 * (SEG + 16)]).unwrap();
    assert!(read(store.as_ref(), &s.key, None).await.is_err());
    assert!(store.get(&s.key).await.is_err());

    // Tampered header (wrapped blob key): fails.
    let mut t = orig.clone();
    t[60] ^= 0x80;
    std::fs::write(&path, &t).unwrap();
    assert!(read(store.as_ref(), &s.key, None).await.is_err());

    // Swapped segments: fails (the position is authenticated).
    let mut t = orig.clone();
    let (a, b) = (HEADER_LEN, HEADER_LEN + SEG + 16);
    let seg0 = orig[a..b].to_vec();
    t[a..b].copy_from_slice(&orig[b..b + SEG + 16]);
    t[b..b + SEG + 16].copy_from_slice(&seg0);
    std::fs::write(&path, &t).unwrap();
    assert!(read(store.as_ref(), &s.key, None).await.is_err());

    std::fs::write(&path, &orig).unwrap();
    assert_eq!(read(store.as_ref(), &s.key, None).await.unwrap(), data);
}

#[tokio::test]
async fn wrong_key_is_refused() {
    let (dir, db, kr) = setup().await;
    let root = dir.path().join("blobs");
    let store = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&root)), kr.clone());
    let k = store.put(b"hola").await.unwrap();
    let sealed = secret::seal_with(&kr, "prueba", "secreto").await.unwrap();

    let err = match Keyring::open(&db, other_master()).await {
        Err(e) => e,
        Ok(_) => panic!("must not open with another master key"),
    };
    assert!(matches!(err, KeyError::WrongKey { .. }));
    assert!(err.to_string().contains("is not the one that encrypted this data"), "{err}");
    // New keys are never created by opening with another key.
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM enc_keys").fetch_one(&db).await.unwrap();
    assert_eq!(n, 2);
    // Even if someone skips the check, nothing decrypts with another key.
    let rogue = Keyring { db: db.clone(), master: other_master() };
    assert!(secret::open_with(&rogue, "prueba", &sealed).await.is_err());
    let rogue_store = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&root)), rogue);
    assert!(rogue_store.get(&k).await.is_err());
}

// ---------- Rotation ----------

#[tokio::test]
async fn kek_and_dek_rotation_keep_data_readable() {
    let dir = tempfile::tempdir().unwrap();
    let tdb = new_db().await;
    let db = tdb.pool.clone();
    let a = other_master();
    let kr = Keyring::open(&db, a.clone()).await.unwrap();
    let root = dir.path().join("blobs");
    let fs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(&root));
    let store = EncryptedBlobStore::new(fs.clone(), kr.clone());
    let k1 = store.put(MARCADOR.as_bytes()).await.unwrap();
    let s1 = secret::seal_with(&kr, "p", "uno").await.unwrap();

    // New master key: only the data keys are rewrapped.
    let before = std::fs::read(root.join(&k1)).unwrap();
    let b = other_master();
    assert_eq!(kr.rotate_kek(b.clone()).await.unwrap(), 2);
    assert_eq!(std::fs::read(root.join(&k1)).unwrap(), before, "the blobs aren't touched");
    assert!(Keyring::open(&db, MasterKey::new(a.provider.clone())).await.is_err(), "the previous key is no longer valid");
    let kr_b = Keyring::open(&db, MasterKey::new(b.provider.clone())).await.unwrap();
    let store_b = EncryptedBlobStore::new(fs.clone(), kr_b.clone());
    assert_eq!(store_b.get(&k1).await.unwrap(), MARCADOR.as_bytes());
    assert_eq!(secret::open_with(&kr_b, "p", &s1).await.unwrap(), "uno");
    assert!(crypto::keys::meta_get(&db, crypto::keys::META_KEK_ROTATED).await.unwrap().is_some());

    // New data key: new data with the new one; existing data is rewrapped in the pass.
    let old_id = kr_b.active_data_id().await.unwrap().unwrap();
    let new_id = kr_b.rotate_dek().await.unwrap();
    assert_ne!(old_id, new_id);
    let k2 = store_b.put(b"nuevo").await.unwrap();
    assert_eq!(store_b.header(&k2).await.unwrap().unwrap().dek_hex(), new_id);
    assert_eq!(store_b.header(&k1).await.unwrap().unwrap().dek_hex(), old_id);
    migrate::request_pass(&db, "rotation").await.unwrap();
    let job = migrate::run_pass(&kr_b, &root, None, None).await.unwrap();
    assert_eq!((job.state.as_str(), job.rewrapped, job.current, job.errors), ("done", 1, 1, 0), "{job:?}");
    assert_eq!(store_b.header(&k1).await.unwrap().unwrap().dek_hex(), new_id);
    assert_eq!(store_b.get(&k1).await.unwrap(), MARCADOR.as_bytes());
    // New data is encrypted with the active key.
    assert_eq!(secret::key_id(&secret::seal_with(&kr_b, "p", "dos").await.unwrap()), Some(new_id.as_str()));
}

// ---------- Blob migration ----------

#[tokio::test]
async fn blob_migration_encrypts_in_place_and_resumes() {
    let (dir, db, kr) = setup().await;
    let root = dir.path().join("blobs");
    let plain = FsBlobStore::new(&root);
    // Blobs from before encryption: raw mail, attachments and a Drive file with its row.
    let mut keys = Vec::new();
    for i in 0..6 {
        keys.push(plain.put(format!("Subject: {i}\r\n\r\n{MARCADOR} {i}").as_bytes()).await.unwrap());
    }
    let doc = pattern(2 * SEG + 3);
    let d = plain.put_stream("drive", blob::once(doc.clone()), u64::MAX).await.unwrap();
    sqlx::query("INSERT INTO drive_blobs (id, backend, key, size, sha256, created_at) VALUES ('b1', 'local', $1, $2, $3, 0)")
        .bind(&d.key)
        .bind(d.size as i64)
        .bind(&d.sha256)
        .execute(&db)
        .await
        .unwrap();
    let enc = EncryptedBlobStore::new(Arc::new(FsBlobStore::new(&root)), kr.clone());

    // First part (as if the server stopped halfway).
    let j = migrate::run_pass(&kr, &root, Some(3), None).await.unwrap();
    assert_eq!((j.state.as_str(), j.total, j.processed, j.encrypted), ("running", 7, 3, 3), "{j:?}");
    let encrypted_now = files(&root).iter().filter(|p| std::fs::read(p).unwrap().starts_with(b"ORBENC01")).count();
    assert_eq!(encrypted_now, 3);
    // Meanwhile both formats are readable.
    for k in &keys {
        assert!(String::from_utf8(enc.get(k).await.unwrap()).unwrap().contains(MARCADOR));
    }
    assert_eq!(read(&enc, &d.key, Some((SEG as u64 - 2, SEG as u64 + 2))).await.unwrap(), &doc[SEG - 2..=SEG + 2]);

    // It resumes where it left off and finishes.
    let j = migrate::run_pass(&kr, &root, None, None).await.unwrap();
    assert_eq!((j.state.as_str(), j.processed, j.encrypted, j.errors), ("done", 7, 7, 0), "{j:?}");
    for p in files(&root) {
        let raw = std::fs::read(&p).unwrap();
        assert!(raw.starts_with(b"ORBENC01") && !contains(&raw, MARCADOR.as_bytes()), "{}", p.display());
    }
    for k in &keys {
        assert!(String::from_utf8(enc.get(k).await.unwrap()).unwrap().contains(MARCADOR));
    }
    assert_eq!(read(&enc, &d.key, None).await.unwrap(), doc);
    // Deduplication still works: the row's hash is the HMAC a new upload would produce.
    let mac: String = sqlx::query_scalar("SELECT sha256 FROM drive_blobs WHERE id = 'b1'").fetch_one(&db).await.unwrap();
    assert_eq!(mac, enc.put_stream("drive", blob::once(doc.clone()), u64::MAX).await.unwrap().sha256);
    // Repeating does nothing.
    assert_eq!(migrate::run_pass(&kr, &root, None, None).await.unwrap().processed, 7);
    migrate::request_pass(&db, "migration").await.unwrap();
    let j = migrate::run_pass(&kr, &root, None, None).await.unwrap();
    assert_eq!((j.encrypted, j.current), (0, 8));
}

// ---------- Fake S3 (as in tests/drive.rs) ----------

#[derive(Clone, Default)]
struct S3Mock {
    objects: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    uploads: Arc<Mutex<HashMap<String, BTreeMap<u32, Vec<u8>>>>>,
}

fn q(uri: &Uri) -> Vec<(String, String)> {
    uri.query()
        .unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (k.to_string(), v.to_string())
        })
        .collect()
}

async fn s3_handler(State(m): State<S3Mock>, method: HMethod, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let resp = |code: u16, body: Vec<u8>| Response::builder().status(code).body(axum::body::Body::from(body)).unwrap();
    let qs = q(&uri);
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    if h("x-amz-content-sha256") != hex::encode(Sha256::digest(&body)) || !h("authorization").contains("Credential=CLAVE/") {
        return resp(403, b"<Error><Code>SignatureDoesNotMatch</Code></Error>".to_vec());
    }
    let key = uri.path().trim_start_matches('/').to_string();
    let get_q = |k: &str| qs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let range = h("range");
    match method {
        HMethod::PUT if get_q("partNumber").is_some() => {
            let n: u32 = get_q("partNumber").unwrap().parse().unwrap();
            m.uploads.lock().unwrap().get_mut(&get_q("uploadId").unwrap()).unwrap().insert(n, body.to_vec());
            Response::builder().header("etag", format!("\"etag{n}\"")).body(axum::body::Body::empty()).unwrap()
        }
        HMethod::PUT => {
            m.objects.lock().unwrap().insert(key, body.to_vec());
            resp(200, vec![])
        }
        HMethod::POST if get_q("uploads").is_some() => {
            let id = format!("up{}", m.uploads.lock().unwrap().len() + 1);
            m.uploads.lock().unwrap().insert(id.clone(), BTreeMap::new());
            resp(200, format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>").into_bytes())
        }
        HMethod::POST if get_q("uploadId").is_some() => {
            let parts = m.uploads.lock().unwrap().remove(&get_q("uploadId").unwrap()).unwrap();
            m.objects.lock().unwrap().insert(key, parts.into_values().flatten().collect());
            resp(200, b"<CompleteMultipartUploadResult/>".to_vec())
        }
        HMethod::GET => match m.objects.lock().unwrap().get(&key) {
            None => resp(404, b"<Error><Code>NoSuchKey</Code></Error>".to_vec()),
            Some(data) => match range.strip_prefix("bytes=").and_then(|r| r.split_once('-')) {
                Some((a, z)) => {
                    let a: usize = a.parse().unwrap();
                    if data.is_empty() || a >= data.len() {
                        return resp(416, b"<Error><Code>InvalidRange</Code></Error>".to_vec());
                    }
                    let z: usize = z.parse::<u64>().unwrap().min(data.len() as u64 - 1) as usize;
                    Response::builder().status(StatusCode::PARTIAL_CONTENT).body(axum::body::Body::from(data[a..=z].to_vec())).unwrap()
                }
                None => resp(200, data.clone()),
            },
        },
        HMethod::DELETE => {
            m.objects.lock().unwrap().remove(&key);
            resp(204, vec![])
        }
        _ => resp(405, vec![]),
    }
}

async fn s3_mock() -> (S3Mock, S3Config) {
    let mock = S3Mock::default();
    let router = Router::new().fallback(s3_handler).layer(axum::extract::DefaultBodyLimit::disable()).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let cfg = S3Config {
        endpoint: format!("http://{addr}"),
        region: "auto".into(),
        bucket: "bucket-rustmail".into(),
        access_key: "CLAVE".into(),
        secret_key: "SECRETO".into(),
        prefix: "rustmail/".into(),
        path_style: true,
    };
    (mock, cfg)
}

#[tokio::test]
async fn s3_backend_stores_only_ciphertext() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (dir, db, kr) = setup().await;
    let (mock, cfg) = s3_mock().await;
    let raw_s3: Arc<dyn BlobStore> = Arc::new(S3BlobStore::new(cfg.clone()));
    let store = EncryptedBlobStore::new(raw_s3.clone(), kr.clone());

    // Large (multipart upload) and small, with the marker inside.
    let mut big = pattern(17 * 1024 * 1024 + 123);
    big[5_000_000..5_000_000 + MARCADOR.len()].copy_from_slice(MARCADOR.as_bytes());
    let s = store.put_stream("drive", blob::once(big.clone()), u64::MAX).await.unwrap();
    let small = store.put_stream("drive", blob::once(MARCADOR.as_bytes().to_vec()), u64::MAX).await.unwrap();
    for (k, v) in mock.objects.lock().unwrap().iter() {
        assert!(v.starts_with(b"ORBENC01") && !contains(v, MARCADOR.as_bytes()), "{k}");
    }
    assert_eq!(read(&store, &s.key, None).await.unwrap(), big);
    assert_eq!(read(&store, &small.key, None).await.unwrap(), MARCADOR.as_bytes());
    let seg = SEG as u64;
    for (a, b) in [(seg - 1, seg), (8 * 1024 * 1024 - 3, 8 * 1024 * 1024 + 3), (big.len() as u64 - 2, big.len() as u64 + 50)] {
        assert_eq!(read(&store, &s.key, Some((a, b))).await.unwrap(), &big[a as usize..=(b.min(big.len() as u64 - 1)) as usize]);
    }

    // An old plaintext object is encrypted in place (same key) and is still readable.
    let old = raw_s3.put_stream("drive", blob::once(format!("viejo {MARCADOR}").into_bytes()), u64::MAX).await.unwrap();
    assert_eq!(read(&store, &old.key, Some((0, 4))).await.unwrap(), b"viejo");
    assert!(matches!(store.upgrade(&old.key).await.unwrap(), crypto::store::Upgrade::Encrypted { .. }));
    let obj = mock.objects.lock().unwrap().get(&format!("bucket-rustmail/rustmail/{}", old.key)).cloned().unwrap();
    assert!(obj.starts_with(b"ORBENC01") && !contains(&obj, MARCADOR.as_bytes()));
    assert_eq!(read(&store, &old.key, None).await.unwrap(), format!("viejo {MARCADOR}").as_bytes());

    // Drive with S3: the store it creates on the fly also encrypts (and deduplication works).
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    storage::save(
        &db,
        &storage::DriveSettings {
            backend: storage::Backend::S3,
            s3: Some(cfg.clone()),
            default_quota_bytes: None,
            max_versions: 10,
            dedupe: true,
        },
    )
    .await
    .unwrap();
    let raw_settings: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'drive'").fetch_one(&db).await.unwrap();
    assert!(!raw_settings.contains("SECRETO"), "the S3 credentials are stored encrypted");
    let local = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(dir.path().join("blobs"))), kr.clone());
    let drive = Drive::new(db.clone(), local);
    mock.objects.lock().unwrap().clear();
    let a = drive
        .create_file(&ana, None, "a.txt", Some("text/plain"), Kind::File, blob::once(MARCADOR.as_bytes().to_vec()), None)
        .await
        .unwrap();
    let b = drive
        .create_file(&ana, None, "b.txt", Some("text/plain"), Kind::File, blob::once(MARCADOR.as_bytes().to_vec()), None)
        .await
        .unwrap();
    assert_eq!(mock.objects.lock().unwrap().len(), 1, "identical content → a single object");
    assert!(mock.objects.lock().unwrap().values().all(|v| v.starts_with(b"ORBENC01") && !contains(v, MARCADOR.as_bytes())));
    for it in [&a, &b] {
        let meta = drive.content_meta(&ana, &it.id, None).await.unwrap();
        assert_eq!(drive.read_all(&meta, 1024).await.unwrap(), MARCADOR.as_bytes());
        assert_eq!(blob::collect(drive.open(&meta, Some((2, 5))).await.unwrap(), 100).await.unwrap(), &MARCADOR.as_bytes()[2..=5]);
    }
}

// ---------- Backups ----------

#[tokio::test]
async fn backup_and_restore_roundtrip() {
    let (dir, db, kr) = setup().await;
    let root = dir.path().join("blobs");
    let store = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&root)), kr.clone());
    let k1 = store.put(MARCADOR.as_bytes()).await.unwrap();
    let big = pattern(3 * SEG + 11);
    let k2 = store.put_stream("drive", blob::once(big.clone()), u64::MAX).await.unwrap().key;
    settings::set(
        &db,
        settings::RELAY,
        &settings::Relay {
            host: "smtp.zeptomail.eu".into(),
            port: 465,
            username: "emailapikey".into(),
            password: MARCADOR.into(),
            security: settings::Security::Tls,
        },
    )
    .await
    .unwrap();

    let out = dir.path().join("copia.obk");
    let rep = backup::create(&db, &dir.tdb.url, kr.master.provider.as_ref(), Some(&root), &out).await.unwrap();
    assert_eq!(rep.blobs, 2);
    let raw = std::fs::read(&out).unwrap();
    // "PGDMP" is the magic of a pg_dump custom-format archive: the dump must only be there encrypted.
    assert!(raw.starts_with(b"ORBBAK01") && !contains(&raw, MARCADOR.as_bytes()) && !contains(&raw, b"PGDMP"));
    assert!(backup::create(&db, &dir.tdb.url, kr.master.provider.as_ref(), Some(&root), &out).await.is_err(), "doesn't overwrite");

    // Restore elsewhere (another empty database) with the same master key.
    let dest = tempfile::tempdir().unwrap();
    let dest_db = db::testing::empty().await;
    let dest_blobs = dest.path().join("blobs");
    let providers: Vec<Arc<dyn KekProvider>> = vec![other_master().provider.clone(), kr.master.provider.clone()];
    let r = backup::restore(&out, &providers, &dest_db.url, &dest_blobs, false).await.unwrap();
    assert_eq!(r.blobs, 2);
    assert!(
        backup::restore(&out, &providers, &dest_db.url, &dest_blobs, false).await.is_err(),
        "without --force it doesn't overwrite the DB"
    );
    let db2 = db::connect(&dest_db.url).await.unwrap();
    let kr2 = Keyring::open(&db2, master()).await.unwrap();
    assert_eq!(settings::relay(&db2).await.unwrap().unwrap().password, MARCADOR);
    let store2 = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&dest_blobs)), kr2);
    assert_eq!(store2.get(&k1).await.unwrap(), MARCADOR.as_bytes());
    assert_eq!(read(store2.as_ref(), &k2, Some((SEG as u64, 2 * SEG as u64))).await.unwrap(), &big[SEG..=2 * SEG]);

    // It doesn't open with another master key; truncated or tampered with, neither.
    let other = tempfile::tempdir().unwrap();
    let other_db = db::testing::empty().await;
    let only_other: Vec<Arc<dyn KekProvider>> = vec![other_master().provider.clone()];
    let e = backup::restore(&out, &only_other, &other_db.url, &other.path().join("b"), false).await.unwrap_err();
    assert!(e.to_string().contains("None of the given master keys"), "{e}");
    let cut = other.path().join("cortada.obk");
    std::fs::write(&cut, &raw[..raw.len() - 40]).unwrap();
    assert!(backup::restore(&cut, &providers, &other_db.url, &other.path().join("b"), false).await.is_err());
    let mut t = raw.clone();
    let n = t.len() / 2;
    t[n] ^= 1;
    std::fs::write(&cut, &t).unwrap();
    assert!(backup::restore(&cut, &providers, &other_db.url, &other.path().join("b"), true).await.is_err());
    assert!(!backup::pg::has_schema(&other_db.url).await.unwrap(), "a tampered backup doesn't leave a half-restored DB");
}

// ---------- No plaintext marker after migrating ----------

#[tokio::test]
async fn no_plaintext_marker_in_db_or_blobs_after_migration() {
    let dir = tempfile::tempdir().unwrap();
    let tdb = new_db().await;
    let db = tdb.pool.clone();
    let root = dir.path().join("blobs");
    // Old install: everything in plaintext (written without going through encryption).
    let u = users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    for (k, v) in [
        (
            "relay",
            serde_json::json!({"host": "smtp.ejemplo.com", "port": 587, "username": "u", "password": MARCADOR, "security": "starttls"}),
        ),
        ("ai", serde_json::json!({"enabled": true, "provider": {"kind": "anthropic", "api_key": MARCADOR}})),
        ("cloudflare", serde_json::json!({"token": MARCADOR, "worker_name": "w"})),
        ("drive", serde_json::json!({"backend": "local", "s3": {"bucket": "b", "access_key": "a", "secret_key": MARCADOR}})),
        ("privacy_proxy_secret", serde_json::json!(MARCADOR)),
        ("inbound_secret", serde_json::json!(MARCADOR)),
    ] {
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2)").bind(k).bind(v.to_string()).execute(&db).await.unwrap();
    }
    sqlx::query("INSERT INTO user_security (user_id, webauthn_id, totp_secret, totp_pending) VALUES ($1, 'f8b9a3c2-0000-4000-8000-000000000001', $2, $3)")
        .bind(&u.id)
        .bind(MARCADOR)
        .bind(MARCADOR)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_user_settings (user_id, config, updated_at) VALUES ($1, $2, 0)")
        .bind(&u.id)
        .bind(format!("{{\"instructions\":\"{MARCADOR}\"}}"))
        .execute(&db)
        .await
        .unwrap();
    let plain = FsBlobStore::new(&root);
    plain.put(format!("From: a@b\r\nSubject: hola\r\n\r\n{MARCADOR}").as_bytes()).await.unwrap();
    plain.put_stream("drive", blob::once(format!("archivo {MARCADOR}").into_bytes()), u64::MAX).await.unwrap();
    plain.put_stream("drive-parts", blob::once(MARCADOR.as_bytes().to_vec()), u64::MAX).await.unwrap();
    // And protected mail (password-encrypted by its module) is wrapped like any other blob.
    plain.put(b"RUSTMAIL-PROTEGIDO-ya-cifrado").await.unwrap();

    // Startup with encryption: secrets right away, blobs in the pass.
    let kr = Keyring::open(&db, master()).await.unwrap();
    assert!(migrate::migrate_secrets(&kr).await.unwrap() >= 8);
    let j = migrate::run_pass(&kr, &root, None, None).await.unwrap();
    assert_eq!((j.state.as_str(), j.encrypted, j.errors), ("done", 4, 0), "{j:?}");
    // The database lives in PostgreSQL: no text column of any table may contain the marker.
    let tables: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name::text, column_name::text FROM information_schema.columns
         WHERE table_schema = 'public' AND data_type IN ('text', 'character varying')",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(tables.len() > 50);
    for (t, c) in &tables {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM \"{t}\" WHERE strpos(\"{c}\", $1) > 0")))
            .bind(MARCADOR)
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(n, 0, "texto en claro en {t}.{c}");
    }
    db.close().await;

    let mut checked = 0;
    for p in files(dir.path()) {
        let raw = std::fs::read(&p).unwrap();
        assert!(!contains(&raw, MARCADOR.as_bytes()), "texto en claro en {}", p.display());
        checked += 1;
    }
    assert!(checked >= 4, "blobs revisados");
    // And everything is still readable.
    let db = db::connect(&tdb.url).await.unwrap();
    let kr = Keyring::open(&db, master()).await.unwrap();
    assert_eq!(settings::relay(&db).await.unwrap().unwrap().password, MARCADOR);
    let enc = EncryptedBlobStore::new(Arc::new(FsBlobStore::new(&root)), kr);
    let mut found = 0;
    for p in files(&root) {
        let key = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if String::from_utf8_lossy(&enc.get(&key).await.unwrap()).contains(MARCADOR) {
            found += 1;
        }
    }
    assert_eq!(found, 3);
}

// ---------- Safe startup and CLI (subprocesses: they don't touch this process's key) ----------

struct Env {
    dir: tempfile::TempDir,
    db: db::testing::DbGuard,
}

impl Env {
    fn cmd(&self, bin: &str, key_file: &Path, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(bin)
            .args(args)
            .env("RUSTMAIL_DATABASE_URL", &self.db.url)
            .env("RUSTMAIL_BLOB_DIR", self.dir.path().join("data/blobs"))
            .env("RUSTMAIL_MASTER_KEY_FILE", key_file)
            .env_remove("RUSTMAIL_MASTER_KEY")
            .env_remove("RUSTMAIL_KMS_KEY_ID")
            .env("RUST_LOG", "error")
            .env("HOME", self.dir.path())
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    }
    fn server(&self, key: &Path, args: &[&str]) -> (i32, String, String) {
        self.cmd(env!("CARGO_BIN_EXE_rustmail"), key, args)
    }
    fn cli(&self, key: &Path, args: &[&str]) -> (i32, String, String) {
        self.cmd(env!("CARGO_BIN_EXE_rustmail-cli"), key, args)
    }
}

#[test]
fn fail_safe_startup_rotation_and_backup_cli() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let env = Env { dir: tempfile::tempdir().unwrap(), db: rt.block_on(db::testing::empty()) };
    let d = env.dir.path().to_path_buf();
    let k1 = d.join("claves/k1.key");

    // Fresh install: generates the key (0600) and warns loudly.
    let (code, _, err) = env.server(&k1, &["add-mailbox", "ana@rustmail.test"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("WARNING") && err.contains("IF IT'S LOST"), "{err}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&k1).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // With the key already created it starts without warnings.
    let (code, _, err) = env.server(&k1, &["inbox", "ana@rustmail.test"]);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("ATENCIÓN"));

    // Key missing with encrypted data: it doesn't start and doesn't create another.
    let missing = d.join("claves/no-existe.key");
    let (code, _, err) = env.server(&missing, &["inbox", "ana@rustmail.test"]);
    assert_eq!(code, 1);
    assert!(err.contains("the master key can't be found"), "{err}");
    assert!(!missing.exists(), "another key is never generated if there is encrypted data");

    // Wrong key.
    let wrong = d.join("claves/otra.key");
    let (code, _, err) = env.cli(&wrong, &["keys", "init", "--out", wrong.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = env.server(&wrong, &["inbox", "ana@rustmail.test"]);
    assert_eq!(code, 1);
    assert!(err.contains("is not the one that encrypted"), "{err}");

    // Open permissions on the key file.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&k1, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (code, _, err) = env.server(&k1, &["inbox", "ana@rustmail.test"]);
        assert_eq!(code, 1);
        assert!(err.contains("too open"), "{err}");
        std::fs::set_permissions(&k1, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    // Master key status, backup and rotation.
    let (code, out, err) = env.cli(&k1, &["keys", "status"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Master key") && out.contains("XChaCha20-Poly1305"), "{out}");
    let copia = d.join("copia.obk");
    let (code, out, err) = env.cli(&k1, &["backup", "create", "--out", copia.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let k2 = d.join("claves/k2.key");
    let (code, out, err) = env.cli(&k1, &["keys", "rotate", "--new-key-file", k2.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(k2.exists() && out.contains("rewrapped"), "{out}");
    assert_eq!(env.server(&k1, &["inbox", "ana@rustmail.test"]).0, 1, "the previous key no longer opens it");
    assert_eq!(env.server(&k2, &["inbox", "ana@rustmail.test"]).0, 0);
    let (code, _, err) = env.server(&k2, &["keys", "rotate", "--data"]);
    assert_eq!(code, 0, "{err}");

    // Restoring the backup made with k1: with k2 it doesn't open; with --key-file k1, it does.
    let (code, _, err) = env.cli(&k2, &["backup", "restore", "--in", copia.to_str().unwrap(), "--force"]);
    assert_eq!(code, 1);
    assert!(err.contains("--key-file"), "{err}");
    let (code, out, err) =
        env.cli(&k2, &["backup", "restore", "--in", copia.to_str().unwrap(), "--key-file", k1.to_str().unwrap(), "--force"]);
    assert_eq!(code, 0, "{out}{err}");
    // The restored DB is the one from before rotating: it opens with k1.
    assert_eq!(env.server(&k1, &["inbox", "ana@rustmail.test"]).0, 0);

    // `db encrypt` (SQLCipher) no longer exists.
    let (code, _, _) = env.cli(&k1, &["db", "encrypt"]);
    assert_ne!(code, 0);
}
