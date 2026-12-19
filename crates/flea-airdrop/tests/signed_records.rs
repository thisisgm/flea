use std::path::Path;
use std::process::Command;
use std::time::SystemTime;

use flea_airdrop::identity::apple;
use time::OffsetDateTime;

#[tokio::test]
async fn accepts_a_signed_record_and_rejects_wrong_signer_expiry_and_tampering() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    openssl(
        root,
        &[
            "req",
            "-new",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-subj",
            "/CN=Test Signing Authority",
            "-days",
            "2",
            "-keyout",
            "ca-key.pem",
            "-out",
            "ca.pem",
        ],
    );
    make_signer(root, "AppleIDValidationRecordSigningTest");
    let now = OffsetDateTime::from(SystemTime::now());
    let hash = "a".repeat(64);
    let anchor = std::fs::read(root.join("ca.pem")).unwrap();
    let valid = sign(root, now, &hash);
    let record = apple::verify_with_anchor(&valid, &anchor).await.unwrap();
    assert_eq!(record.account, "12345");
    assert!(record.hashes.contains(&hash));
    assert!(apple::verify(&valid).await.is_err());

    let mut corrupt = valid.clone();
    let pos = corrupt
        .windows(hash.len())
        .position(|window| window == hash.as_bytes())
        .unwrap();
    corrupt[pos] ^= 1;
    assert!(apple::verify_with_anchor(&corrupt, &anchor).await.is_err());

    let expired = sign(root, now - time::Duration::days(2), &hash);
    assert!(apple::verify_with_anchor(&expired, &anchor).await.is_err());

    make_signer(root, "com.apple.idms.appleid.prd.12345");
    let replay = sign(root, now, &hash);
    assert!(apple::verify_with_anchor(&replay, &anchor).await.is_err());
}

fn make_signer(dir: &Path, common_name: &str) {
    openssl(
        dir,
        &[
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-subj",
            &format!("/CN={common_name}"),
            "-keyout",
            "leaf-key.pem",
            "-out",
            "leaf.csr",
        ],
    );
    openssl(
        dir,
        &[
            "x509",
            "-req",
            "-in",
            "leaf.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca-key.pem",
            "-CAcreateserial",
            "-days",
            "2",
            "-out",
            "leaf.pem",
        ],
    );
}

fn sign(dir: &Path, date: OffsetDateTime, hash: &str) -> Vec<u8> {
    let date = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        date.year(),
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second()
    );
    let record = format!(
        "<plist version=\"1.0\"><dict>\
         <key>altDsID</key><string>12345</string>\
         <key>ValidAsOf</key><date>{date}</date>\
         <key>SuggestValidDuration</key><integer>3600</integer>\
         <key>ValidatedEmailHashes</key><array><string>{hash}</string></array>\
         </dict></plist>"
    );
    std::fs::write(dir.join("record.plist"), record).unwrap();
    openssl(
        dir,
        &[
            "cms",
            "-sign",
            "-nodetach",
            "-binary",
            "-in",
            "record.plist",
            "-signer",
            "leaf.pem",
            "-inkey",
            "leaf-key.pem",
            "-outform",
            "DER",
            "-out",
            "record.der",
        ],
    );
    std::fs::read(dir.join("record.der")).unwrap()
}

fn openssl(dir: &Path, args: &[&str]) {
    let output = Command::new("openssl")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
