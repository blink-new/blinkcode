//! A slim Linux container often holds no certificates at all, and then no host could be trusted.
//! Mozilla's list, which is part of the program, takes their place there and only there: where the
//! system has certificates, it decides alone.

use openssl_probe::ProbeResult;
use reqwest::Certificate;

pub(crate) fn roots_when_missing(system: &ProbeResult) -> Vec<Certificate> {
    if has_certificates(system) {
        return Vec::new();
    }
    let list = webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter();
    list.filter_map(|root| Certificate::from_der(root).ok()).collect()
}

/// The folder alone says nothing: some images come with an empty one.
fn has_certificates(system: &ProbeResult) -> bool {
    let has_file =
        system.cert_file.as_ref().is_some_and(|file| file.metadata().is_ok_and(|data| data.len() > 0));
    let in_folder =
        system.cert_dir.iter().any(|folder| folder.read_dir().is_ok_and(|mut files| files.next().is_some()));
    has_file || in_folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mozillas_list_is_used_only_where_the_system_has_none() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = folder.path().join("bundle.crt");
        let certs = folder.path().join("certs");
        std::fs::create_dir(&certs).unwrap();
        std::fs::write(&bundle, "").unwrap();
        let count = |cert_file, cert_dir| roots_when_missing(&ProbeResult { cert_file, cert_dir }).len();
        assert!(count(None, Vec::new()) > 100);
        assert!(count(Some(bundle.clone()), vec![certs.clone()]) > 100, "an empty file and an empty folder");
        std::fs::write(&bundle, "x").unwrap();
        assert_eq!(count(Some(bundle), Vec::new()), 0);
        std::fs::write(certs.join("one.pem"), "x").unwrap();
        assert_eq!(count(None, vec![certs]), 0);
    }
}
