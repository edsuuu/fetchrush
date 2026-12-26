use std::error::Error;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

use crate::{Server, connection, listen_in_range};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

impl Server {
    /// Servidor HTTPS com um certificado de `127.0.0.1` feito na hora. Devolve também, em PEM, a
    /// autoridade que o assinou: sem ela o certificado é desconhecido para qualquer cliente. As
    /// chaves só existem na memória.
    ///
    /// # Panics
    ///
    /// Se o sistema não deixar criar o servidor. É ferramenta de teste: não há o que recuperar.
    pub fn https_in_range() -> (Self, String) {
        Self::https_with(listen_in_range()).expect("o servidor de falhas não subiu com HTTPS")
    }

    fn https_with(listener: TcpListener) -> Result<(Self, String), Box<dyn Error>> {
        let mut data = validity(CertificateParams::default());
        data.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        data.distinguished_name.push(DnType::CommonName, "Autoridade de teste do Fetchrush");
        let authority = CertifiedIssuer::self_signed(data, KeyPair::generate()?)?;

        let mut data = validity(CertificateParams::new(["127.0.0.1".to_owned()])?);
        data.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let key = KeyPair::generate()?;
        let certificate = data.signed_by(&key, &authority)?;

        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], PrivateKeyDer::try_from(key.serialize_der())?)?;
        let tls = TlsAcceptor::from(Arc::new(config));
        let server = Self::spawn_server("https", listener, move |stream, routes| {
            let tls = tls.clone();
            async move { connection::serve(tls.accept(stream).await?, &routes).await }
        })?;
        Ok((server, authority.pem()))
    }
}

/// O macOS recusa certificado de servidor que valha mais de 825 dias, e o padrão do `rcgen` vai até 4096.
fn validity(mut data: CertificateParams) -> CertificateParams {
    let now = SystemTime::now();
    data.not_before = (now - DAY).into();
    data.not_after = (now + 30 * DAY).into();
    data
}
