//! Direct delivery DKIM private keys encrypted at rest (`enc:v1:`), and migration of the ones
//! stored in plaintext before encryption was turned on. Separate binary: it installs a global master key.

use rustmail::{
    crypto::{
        self,
        kek::{KeySource, LocalKek},
        keys::{Keyring, MasterKey},
        migrate,
    },
    db,
    direct_send::dkim,
};
use std::sync::Arc;

#[tokio::test]
async fn dkim_private_keys_are_sealed_and_migrated() {
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();

    // Before encryption: plaintext (base64 of the DER).
    dkim::ensure_keys(&db, "antes.test").await.unwrap();
    let plain: String = sqlx::query_scalar("SELECT private_key FROM dkim_keys WHERE domain = 'antes.test' AND algorithm = 'rsa'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!plain.starts_with("enc:v1:"));

    let m = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
    crypto::install(m.clone());
    let kr = Keyring::open(&db, m).await.unwrap();
    assert!(migrate::plaintext_secrets(&db).await.unwrap() >= 2, "plaintext DKIM keys count as pending");
    migrate::migrate_secrets(&kr).await.unwrap();

    dkim::ensure_keys(&db, "despues.test").await.unwrap();
    let all: Vec<String> = sqlx::query_scalar("SELECT private_key FROM dkim_keys").fetch_all(&db).await.unwrap();
    assert!(all.len() >= 4 && all.iter().all(|k| k.starts_with("enc:v1:")), "todas cifradas: {all:?}");
    assert_eq!(migrate::plaintext_secrets(&db).await.unwrap(), 0);

    // And they still sign.
    for d in ["antes.test", "despues.test"] {
        let raw = format!("From: <a@{d}>\r\nTo: <b@x.test>\r\nSubject: hola\r\n\r\ncuerpo\r\n");
        let signed = dkim::sign(&db, raw.as_bytes()).await.unwrap().expect("signed");
        assert!(String::from_utf8_lossy(&signed).starts_with("DKIM-Signature:"));
    }
}
