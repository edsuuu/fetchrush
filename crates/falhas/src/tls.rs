use std::error::Error;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

use crate::{Servidor, conexao, escutar_na_faixa};

const DIA: Duration = Duration::from_secs(24 * 60 * 60);

impl Servidor {
    /// Servidor HTTPS com um certificado de `127.0.0.1` feito na hora. Devolve também, em PEM, a
    /// autoridade que o assinou: sem ela o certificado é desconhecido para qualquer cliente. As
    /// chaves só existem na memória.
    ///
    /// # Panics
    ///
    /// Se o sistema não deixar criar o servidor. É ferramenta de teste: não há o que recuperar.
    pub fn https_na_faixa() -> (Self, String) {
        Self::https_com(escutar_na_faixa()).expect("o servidor de falhas não subiu com HTTPS")
    }

    fn https_com(escuta: TcpListener) -> Result<(Self, String), Box<dyn Error>> {
        let mut dados = validade(CertificateParams::default());
        dados.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        dados.distinguished_name.push(DnType::CommonName, "Autoridade de teste do Puxa");
        let autoridade = CertifiedIssuer::self_signed(dados, KeyPair::generate()?)?;

        let mut dados = validade(CertificateParams::new(["127.0.0.1".to_owned()])?);
        dados.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let chave = KeyPair::generate()?;
        let certificado = dados.signed_by(&chave, &autoridade)?;

        let configuracao = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![certificado.der().clone()], PrivateKeyDer::try_from(chave.serialize_der())?)?;
        let tls = TlsAcceptor::from(Arc::new(configuracao));
        let servidor = Self::subir("https", escuta, move |fluxo, rotas| {
            let tls = tls.clone();
            async move { conexao::atender(tls.accept(fluxo).await?, &rotas).await }
        })?;
        Ok((servidor, autoridade.pem()))
    }
}

/// O macOS recusa certificado de servidor que valha mais de 825 dias, e o padrão do `rcgen` vai até 4096.
fn validade(mut dados: CertificateParams) -> CertificateParams {
    let agora = SystemTime::now();
    dados.not_before = (agora - DIA).into();
    dados.not_after = (agora + 30 * DIA).into();
    dados
}
