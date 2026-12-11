//! Claves privadas DKIM de la entrega directa cifradas en reposo (`enc:v1:`), y migración de las
//! guardadas en claro antes de activar el cifrado. Binario aparte: instala una clave maestra global.

use rustmail::{
    crypto::{self, kek::{KeySource, LocalKek}, keys::{Keyring, MasterKey}, migrate},
    db,
    direct_send::dkim,
};
use std::sync::Arc;

#[tokio::test]
async fn dkim_private_keys_are_sealed_and_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();

    // Antes del cifrado: en claro (base64 del DER).
    dkim::ensure_keys(&db, "antes.test").await.unwrap();
    let plain: String = sqlx::query_scalar("SELECT private_key FROM dkim_keys WHERE domain = 'antes.test' AND algorithm = 'rsa'").fetch_one(&db).await.unwrap();
    assert!(!plain.starts_with("enc:v1:"));

    let m = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
    crypto::install(m.clone());
    let kr = Keyring::open(&db, m).await.unwrap();
    assert!(migrate::plaintext_secrets(&db).await.unwrap() >= 2, "las claves DKIM en claro cuentan como pendientes");
    migrate::migrate_secrets(&kr).await.unwrap();

    dkim::ensure_keys(&db, "despues.test").await.unwrap();
    let all: Vec<String> = sqlx::query_scalar("SELECT private_key FROM dkim_keys").fetch_all(&db).await.unwrap();
    assert!(all.len() >= 4 && all.iter().all(|k| k.starts_with("enc:v1:")), "todas cifradas: {all:?}");
    assert_eq!(migrate::plaintext_secrets(&db).await.unwrap(), 0);

    // Y siguen firmando.
    for d in ["antes.test", "despues.test"] {
        let raw = format!("From: <a@{d}>\r\nTo: <b@x.test>\r\nSubject: hola\r\n\r\ncuerpo\r\n");
        let signed = dkim::sign(&db, raw.as_bytes()).await.unwrap().expect("firmado");
        assert!(String::from_utf8_lossy(&signed).starts_with("DKIM-Signature:"));
    }
}
