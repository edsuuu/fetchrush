use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::estado::Erro;
use super::nome::tem_extensao;

/// O que o servidor garante mudar quando o arquivo muda. Só o forte entra aqui: é ele que
/// permite juntar pedaços de respostas diferentes (RFC 9110, 8.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Validador {
    Etag(String),
    UltimaModificacao(String),
}

/// Os cabeçalhos de uma resposta que decidem se ela pode ser usada. Cabeçalho presente mas
/// ilegível vem como texto vazio, para não passar por ausente.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cabecalhos<'a> {
    pub etag: Option<&'a str>,
    pub ultima_modificacao: Option<&'a str>,
    pub data: Option<&'a str>,
    pub content_range: Option<&'a str>,
    /// `Content-Type`.
    pub tipo: Option<&'a str>,
    /// `Content-Encoding`.
    pub codificacao: Option<&'a str>,
}

impl Cabecalhos<'_> {
    /// Confere, antes do primeiro byte, se o corpo é mesmo o arquivo com este nome.
    pub fn conferir_conteudo(&self, nome: &str) -> Result<(), Erro> {
        let tipo = self.tipo.and_then(|tipo| tipo.split(';').next()).unwrap_or_default().trim();
        let pagina = ["text/html", "application/xhtml+xml"].iter().any(|html| html.eq_ignore_ascii_case(tipo));
        if pagina && !tem_extensao(nome, &["html", "htm", "xhtml"]) {
            return Err(Erro::Pagina);
        }
        let codificacao = self.codificacao.unwrap_or_default().trim().to_ascii_lowercase();
        // Nome que já tem a extensão da compressão: o servidor só rotulou o que o arquivo é.
        let so_rotulou = match codificacao.as_str() {
            "" | "identity" => true,
            "gzip" | "x-gzip" => tem_extensao(nome, &["gz", "tgz"]),
            "br" => tem_extensao(nome, &["br"]),
            "zstd" => tem_extensao(nome, &["zst"]),
            _ => false,
        };
        if so_rotulou { Ok(()) } else { Err(Erro::Comprimido(codificacao)) }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Veredito {
    Aceita,
    /// O arquivo não é mais o da sonda, ou não dá para provar que é.
    Mudou,
    /// O servidor respondeu outra coisa que não o intervalo pedido.
    Recusa,
}

impl Validador {
    /// `Last-Modified` só vale sem `ETag` e com um `Date` pelo menos 1 segundo depois: antes
    /// disso o arquivo ainda pode mudar dentro do mesmo segundo sem a data mudar.
    pub fn forte(cabecalhos: &Cabecalhos) -> Option<Self> {
        if let Some(etag) = cabecalhos.etag {
            let forte = etag.len() >= 2 && etag.starts_with('"') && etag.ends_with('"');
            return forte.then(|| Self::Etag(etag.to_owned()));
        }
        let ultima = cabecalhos.ultima_modificacao?;
        let modificado = httpdate::parse_http_date(ultima).ok()?;
        let respondido = httpdate::parse_http_date(cabecalhos.data?).ok()?;
        let distancia = respondido.duration_since(modificado).ok()?;
        (distancia >= Duration::from_secs(1)).then(|| Self::UltimaModificacao(ultima.to_owned()))
    }

    pub fn if_range(&self) -> &str {
        match self {
            Self::Etag(valor) | Self::UltimaModificacao(valor) => valor,
        }
    }

    fn confere(&self, cabecalhos: &Cabecalhos) -> bool {
        match self {
            Self::Etag(valor) => cabecalhos.etag == Some(valor),
            Self::UltimaModificacao(valor) => cabecalhos.ultima_modificacao == Some(valor),
        }
    }

    /// Confere uma resposta 206 antes do primeiro byte.
    pub fn julgar(&self, cabecalhos: &Cabecalhos, inicio: u64, total: u64) -> Veredito {
        let Some(intervalo) = cabecalhos.content_range.and_then(Intervalo::ler) else {
            return Veredito::Recusa;
        };
        if !self.confere(cabecalhos) || intervalo.total != Some(total) {
            return Veredito::Mudou;
        }
        if intervalo.inicio != inicio {
            return Veredito::Recusa;
        }
        Veredito::Aceita
    }
}

/// Se o servidor aceita trechos: o total e o validador, tirados da resposta 206 a `bytes=0-0`.
pub fn aceita_trechos(cabecalhos: &Cabecalhos) -> Option<(u64, Validador)> {
    let intervalo = Intervalo::ler(cabecalhos.content_range?)?;
    let total = intervalo.total.filter(|_| intervalo.inicio == 0)?;
    Some((total, Validador::forte(cabecalhos)?))
}

struct Intervalo {
    inicio: u64,
    total: Option<u64>,
}

impl Intervalo {
    fn ler(texto: &str) -> Option<Self> {
        let (unidade, resto) = texto.trim().split_once(' ')?;
        let (intervalo, total) = resto.split_once('/')?;
        let (inicio, fim) = intervalo.split_once('-')?;
        let (inicio, fim) = (inicio.trim().parse().ok()?, fim.trim().parse().ok()?);
        let total: Option<u64> = if total.trim() == "*" { None } else { Some(total.trim().parse().ok()?) };
        let coerente = unidade.eq_ignore_ascii_case("bytes") && inicio <= fim && total.is_none_or(|total| fim < total);
        coerente.then_some(Self { inicio, total })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const ANTES: &str = "Wed, 23 Dec 2026 10:00:00 GMT";
    const DEPOIS: &str = "Wed, 23 Dec 2026 10:00:01 GMT";

    fn etag(valor: &str) -> Cabecalhos<'_> {
        Cabecalhos { etag: Some(valor), ..Cabecalhos::default() }
    }

    fn data(ultima_modificacao: &'static str, data: Option<&'static str>) -> Cabecalhos<'static> {
        Cabecalhos { ultima_modificacao: Some(ultima_modificacao), data, ..Cabecalhos::default() }
    }

    #[test]
    fn etag_so_e_forte_com_aspas_e_sem_w() {
        assert_eq!(Validador::forte(&etag("\"v1\"")), Some(Validador::Etag("\"v1\"".into())));
        for fraco in ["W/\"v1\"", "v1", "\"", ""] {
            assert_eq!(Validador::forte(&etag(fraco)), None, "{fraco}");
        }
    }

    #[test]
    fn last_modified_so_e_forte_com_date_posterior() {
        assert_eq!(Validador::forte(&data(ANTES, Some(DEPOIS))), Some(Validador::UltimaModificacao(ANTES.into())));
        assert_eq!(Validador::forte(&data(ANTES, Some(ANTES))), None);
        assert_eq!(Validador::forte(&data(DEPOIS, Some(ANTES))), None);
        assert_eq!(Validador::forte(&data(ANTES, None)), None);
        assert_eq!(Validador::forte(&data("ontem", Some(DEPOIS))), None);
    }

    #[test]
    fn etag_fraco_nao_deixa_o_last_modified_no_lugar() {
        let cabecalhos = Cabecalhos { etag: Some("W/\"v1\""), ..data(ANTES, Some(DEPOIS)) };

        assert_eq!(Validador::forte(&cabecalhos), None);
    }

    #[test]
    fn sonda_aceita_trechos_so_com_total_e_validador_forte() {
        let com = |content_range, valor| Cabecalhos { content_range: Some(content_range), ..etag(valor) };

        assert_eq!(aceita_trechos(&com("bytes 0-0/10", "\"a\"")).map(|(total, _)| total), Some(10));
        assert!(aceita_trechos(&com("bytes 0-0/*", "\"a\"")).is_none());
        assert!(aceita_trechos(&com("bytes 0-0/10", "W/\"a\"")).is_none());
        assert!(aceita_trechos(&com("bytes 1-1/10", "\"a\"")).is_none());
        for torto in ["bytes 0-0/0", "bytes */10", "itens 0-0/10", "bytes 0-0", "bytes 5-2/10", ""] {
            assert!(aceita_trechos(&com(torto, "\"a\"")).is_none(), "{torto}");
        }
    }

    #[test]
    fn pagina_so_serve_para_nome_de_pagina() {
        let serve = |tipo, nome| Cabecalhos { tipo: Some(tipo), ..Cabecalhos::default() }.conferir_conteudo(nome);

        for tipo in ["text/html", "Text/HTML; charset=utf-8", "application/xhtml+xml"] {
            for nome in ["disco.iso", "baixar", "html"] {
                assert!(matches!(serve(tipo, nome), Err(Erro::Pagina)), "{tipo} {nome}");
            }
            assert!(["index.html", "a.HTM", "b.xhtml"].iter().all(|nome| serve(tipo, nome).is_ok()));
        }
        assert!(serve("application/octet-stream", "disco.iso").is_ok());
    }

    #[test]
    fn compressao_so_serve_para_nome_que_ja_e_comprimido() {
        let serve = |codificacao, nome| {
            Cabecalhos { codificacao: Some(codificacao), ..Cabecalhos::default() }.conferir_conteudo(nome).is_ok()
        };

        for (codificacao, nome) in
            [("gzip", "a.tar.gz"), ("X-GZip", "a.TGZ"), ("br", "a.br"), ("zstd", "a.zst"), ("identity", "a.iso")]
        {
            assert!(serve(codificacao, nome), "{codificacao} {nome}");
        }
        for (codificacao, nome) in
            [("gzip", "a.iso"), ("gzip", "gz"), ("br", "a.gz"), ("deflate", "a.gz"), ("gzip, br", "a.gz")]
        {
            assert!(!serve(codificacao, nome), "{codificacao} {nome}");
        }
    }

    #[test]
    fn julga_cada_resposta_antes_do_primeiro_byte() {
        let guardado = Validador::Etag("\"a\"".into());
        let julgar = |content_range, valor| guardado.julgar(&Cabecalhos { content_range, ..etag(valor) }, 50, 100);

        assert_eq!(julgar(Some("bytes 50-99/100"), "\"a\""), Veredito::Aceita);
        assert_eq!(julgar(Some("bytes 50-79/100"), "\"a\""), Veredito::Aceita);
        assert_eq!(julgar(Some("bytes 50-99/100"), "\"b\""), Veredito::Mudou);
        assert_eq!(julgar(Some("bytes 50-99/101"), "\"a\""), Veredito::Mudou);
        assert_eq!(julgar(Some("bytes 50-99/*"), "\"a\""), Veredito::Mudou);
        assert_eq!(julgar(Some("bytes 51-99/100"), "\"a\""), Veredito::Recusa);
        assert_eq!(julgar(None, "\"a\""), Veredito::Recusa);
        assert_eq!(
            guardado.julgar(&Cabecalhos { content_range: Some("bytes 50-99/100"), ..Cabecalhos::default() }, 50, 100),
            Veredito::Mudou
        );
    }
}
