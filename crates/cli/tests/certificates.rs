//! A company that checks traffic signs every connection with a certificate of its own.
#![allow(clippy::unwrap_used)]

use std::{process::Command, sync::Arc};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::{TlsAcceptor, rustls};

/// Answers for the account service and for the releases. Returns its address and the PEM of the
/// authority behind it.
async fn company_server() -> (String, String) {
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let mut ca = rcgen::CertificateParams::new(Vec::new()).unwrap();
    ca.distinguished_name.push(rcgen::DnType::CommonName, "A company nobody knows");
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let pem = ca.self_signed(&ca_key).unwrap().pem();
    let key = rcgen::KeyPair::generate().unwrap();
    let leaf = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    let leaf = leaf.signed_by(&key, &rcgen::Issuer::new(ca, ca_key)).unwrap();
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], key.serialize_der().try_into().unwrap())
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            // A program that refuses the certificate ends the connection here.
            let Ok(mut stream) = acceptor.accept(stream).await else { continue };
            let mut request = vec![0; 8192];
            let Ok(size) = stream.read(&mut request).await else { continue };
            let latest = String::from_utf8_lossy(&request[..size]).starts_with("GET /releases/latest");
            let (status, body) = if latest {
                ("302 Found\r\nlocation: /releases/tag/v9.0.0", "")
            } else {
                ("200 OK", r#"{"data": {"plan": "pro", "remaining": 5, "plan_credits": 1}}"#)
            };
            let head =
                format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            if stream.write_all(format!("{head}{body}").as_bytes()).await.is_ok() {
                // The other side may have hung up first.
                let _ = stream.shutdown().await;
            }
        }
    });
    (format!("https://localhost:{port}"), pem)
}

/// F-0400: with an authority in the system's store nothing has to be set, and a private one
/// counts once its file is named. The Linux libraries read the store's folder from
/// `SSL_CERT_DIR`, so the store of the test machine stays as it is.
#[tokio::test(flavor = "multi_thread")]
#[cfg(target_os = "linux")]
async fn an_authority_of_the_system_or_of_a_named_file_is_trusted() {
    let (server, pem) = company_server().await;
    let home = tempfile::tempdir().unwrap();
    let (store, empty) = (home.path().join("store"), home.path().join("other"));
    for folder in [&store, &empty] {
        std::fs::create_dir(folder).unwrap();
        // Not empty, or Mozilla's list would take its place.
        std::fs::write(folder.join("README"), "Certificates").unwrap();
    }
    // Files in there are named by a hash of the authority.
    std::fs::write(store.join("5ad8a5d6.0"), &pem).unwrap();
    let file = home.path().join("company.pem");
    std::fs::write(&file, &pem).unwrap();
    let run = |folder: &std::path::Path, named: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
        command.args(["auth", "status"]).current_dir(home.path()).env_clear();
        command.env("HOME", home.path()).env("BLINKCODE_HOME", home.path());
        command.env("BLINK_API_KEY", "blnk_ak_1111111111111111one1");
        command.env("BLINK_APP_URL", &server).env("BLINK_APIS_URL", &server);
        command.env("SSL_CERT_DIR", folder);
        if let Some(name) = named {
            command.env(name, &file);
        }
        let output = command.output().unwrap();
        (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    let (code, text) = run(&store, None);
    assert!(code == Some(0) && text.contains("Plan: pro"), "in the system's store: {text}");
    let (code, text) = run(&empty, None);
    assert!(code == Some(1) && text.contains("The certificate of localhost"), "nowhere: {text}");
    for name in ["SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "BLINKCODE_CA_CERTS"] {
        let (code, text) = run(&empty, Some(name));
        assert!(code == Some(0) && text.contains("Plan: pro"), "{name}: {text}");
    }
}

/// MODEL-072, MODEL-073
#[tokio::test(flavor = "multi_thread")]
async fn sign_in_and_updates_trust_the_company_certificate_too() {
    let (server, pem) = company_server().await;
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("company.pem");
    std::fs::write(&file, pem).unwrap();
    let run = |arguments: &[&str], trusted: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
        command.args(arguments).current_dir(home.path()).env_clear();
        for name in ["HOME", "USERPROFILE", "BLINKCODE_HOME"] {
            command.env(name, home.path());
        }
        command.env("BLINK_API_KEY", "blnk_ak_1111111111111111one1");
        command.env("BLINK_APP_URL", &server).env("BLINK_APIS_URL", &server);
        command.env("BLINKCODE_RELEASES_URL", format!("{server}/releases"));
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        if trusted {
            command.env("NODE_EXTRA_CA_CERTS", &file);
        }
        let output = command.output().unwrap();
        let text = [output.stdout, output.stderr].concat();
        (output.status.code(), String::from_utf8(text).unwrap())
    };
    for (command, answer) in [(["auth", "status"], "Plan: pro"), (["update", "--check"], "Blink Code 9.0.0")]
    {
        let (code, text) = run(&command, true);
        assert!(code == Some(0) && text.contains(answer), "{command:?}: {text}");
        let (code, text) = run(&command, false);
        assert_eq!(code, Some(1), "{command:?}: {text}");
        assert!(text.contains("The certificate of localhost"), "{command:?}: {text}");
    }
}
