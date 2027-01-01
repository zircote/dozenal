//! Which files add certificates. The tests of `mcpref-auth` use them with an issuer.

#[cfg(test)]
mod certificates {
    use mcpref_https::{CertificateError, Https};

    #[test]
    fn a_file_without_certificates_is_refused() {
        let key = rcgen::KeyPair::generate().unwrap().serialize_pem();
        let damaged = "-----BEGIN CERTIFICATE-----\nZGFtYWdlZA==\n-----END CERTIFICATE-----\n";
        for (text, expected) in [
            ("", CertificateError::Missing),
            ("not a certificate", CertificateError::Missing),
            (key.as_str(), CertificateError::Invalid),
            (damaged, CertificateError::Invalid),
        ] {
            let error = Https::new(Some(text.as_bytes())).unwrap_err();
            assert_eq!(error, expected, "{text}");
        }
    }
}
