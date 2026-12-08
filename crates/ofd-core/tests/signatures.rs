//! Integration tests for GB/T 33190 §18, GB/T 38540 (SES v4), GM/T 0031 (SES v1),
//! and GM/T 0010 (SM2 CMS SignedData) signature verification against real fixtures.

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use ofdmanager_core::sign::{CryptoStatus, SignatureFormat, TrustStatus};

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    std::fs::read(&path).expect("read fixture")
}

#[test]
fn verifies_real_ses_v4_v1_and_sm2_cms_fixtures() {
    let fixtures = [
        (
            "v4-ride-right.ofd",
            SignatureFormat::SesV4,
            true,
            CryptoStatus::Verified,
        ),
        (
            "draw-param-ref.ofd",
            SignatureFormat::SesV4,
            true,
            CryptoStatus::Verified,
        ),
        (
            "multi-999.ofd",
            SignatureFormat::SesV4,
            true,
            CryptoStatus::Verified,
        ),
        (
            "sample-1.ofd",
            SignatureFormat::SesV4,
            true,
            CryptoStatus::Verified,
        ),
        // zsbk.ofd: protected files were modified post-signing, while Signature.xml & SM2 sig match.
        (
            "zsbk.ofd",
            SignatureFormat::SesV4,
            false,
            CryptoStatus::Verified,
        ),
        // n.ofd: SES v1 sample whose Signature.xml was modified post-signing (detects DataHashMismatch!).
        (
            "n.ofd",
            SignatureFormat::SesV1,
            false,
            CryptoStatus::DataHashMismatch,
        ),
        (
            "path-clip.ofd",
            SignatureFormat::CmsSignedData,
            true,
            CryptoStatus::Verified,
        ),
    ];

    for (name, expected_format, expect_all_integrity_ok, expected_crypto) in fixtures {
        let bytes = fixture_bytes(name);
        let pkg = ofdmanager_core::open(bytes.clone()).expect("open fixture");
        let doc = &pkg.documents[0];
        assert!(!doc.signatures.is_empty(), "{name} should have signatures");

        let reports = ofdmanager_core::sign::verify(bytes, &doc.signatures).expect("verify");
        assert_eq!(reports.len(), doc.signatures.len());

        for r in &reports {
            eprintln!(
                "{name} sig={} format={:?} integrity={} data_hash={:?} crypto={:?} seal_crypto={:?} trust={:?} signer={:?}",
                r.id,
                r.format,
                r.integrity_ok(),
                r.data_hash_ok,
                r.crypto_status,
                r.seal_crypto_status,
                r.trust_status,
                r.signer_cert.as_ref().and_then(|c| c.subject_cn.as_deref())
            );
            assert_eq!(r.format, expected_format, "{name} sig {}", r.id);
            assert!(
                r.signer_cert.is_some(),
                "{name} sig {} should parse X.509 cert",
                r.id
            );
            assert_eq!(
                r.trust_status,
                TrustStatus::UntrustedNoAnchor,
                "{name} sig {} must honestly report no CA anchor",
                r.id
            );
            assert_eq!(
                r.crypto_status, expected_crypto,
                "{name} sig {} SM2 cryptographic status mismatch",
                r.id
            );
            if expect_all_integrity_ok {
                assert!(
                    r.integrity_ok(),
                    "{name} sig {} protected file digests must pass",
                    r.id
                );
                assert!(
                    r.crypto_ok(),
                    "{name} sig {} overall crypto_ok must be true",
                    r.id
                );
            }
        }
    }
}

#[test]
fn tampering_signature_xml_is_detected_by_data_hash_check() {
    let orig = fixture_bytes("v4-ride-right.ofd");
    // Rebuild ZIP with 1 byte flipped inside Doc_0/Signs/Sign_0/Signature.xml (whitespace appended).
    let mut reader = zip::ZipArchive::new(Cursor::new(&orig)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for i in 0..reader.len() {
            let mut f = reader.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name.ends_with("Signature.xml") {
                data.extend_from_slice(b"\n");
            }
            writer.start_file(&name, opts).unwrap();
            writer.write_all(&data).unwrap();
        }
        writer.finish().unwrap();
    }
    let tampered = out.into_inner();
    let pkg = ofdmanager_core::open(tampered.clone()).unwrap();
    let reports = ofdmanager_core::sign::verify(tampered, &pkg.documents[0].signatures).unwrap();
    assert_eq!(reports[0].data_hash_ok, Some(false));
    assert_eq!(reports[0].crypto_status, CryptoStatus::DataHashMismatch);
    assert!(!reports[0].crypto_ok());
}

#[test]
fn spoofing_seal_esl_without_touching_signed_value_is_detected() {
    // Pick a signed fixture that ships a separate Seal.esl referenced by Seal/BaseLoc.
    let orig = fixture_bytes("v4-ride-right.ofd");
    let orig_pkg = ofdmanager_core::open(orig.clone()).unwrap();
    let has_separate_esl = orig_pkg.documents[0].signatures.iter().any(|s| {
        s.seal_loc
            .as_deref()
            .is_some_and(|sl| !sl.is_empty() && Some(sl) != s.signed_value_loc.as_deref())
    });
    assert!(
        has_separate_esl,
        "v4-ride-right.ofd should have a separate Seal.esl"
    );

    // Flip 1 byte in Seal.esl while leaving SignedValue.dat and Signature.xml intact.
    let mut reader = zip::ZipArchive::new(Cursor::new(&orig)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for i in 0..reader.len() {
            let mut f = reader.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name.to_ascii_lowercase().ends_with(".esl") {
                data.clear();
                data.extend_from_slice(b"spoofed-seal-bytes");
            }
            writer.start_file(&name, opts).unwrap();
            writer.write_all(&data).unwrap();
        }
        writer.finish().unwrap();
    }
    let spoofed = out.into_inner();
    let pkg = ofdmanager_core::open(spoofed.clone()).unwrap();
    let reports = ofdmanager_core::sign::verify(spoofed, &pkg.documents[0].signatures).unwrap();
    assert!(!reports.is_empty());
    assert_eq!(
        reports[0].seal_crypto_status,
        Some(CryptoStatus::SignatureInvalid)
    );
    assert!(!reports[0].crypto_ok());
}
