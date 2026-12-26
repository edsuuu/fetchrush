use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::name::has_extension;
use super::state::Error;

/// O que o servidor garante mudar quando o arquivo muda. Só o forte entra aqui: é ele que
/// permite juntar pedaços de respostas diferentes (RFC 9110, 8.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Validator {
    Etag(String),
    LastModified(String),
}

/// Os cabeçalhos de uma resposta que decidem se ela pode ser usada. Cabeçalho presente mas
/// ilegível vem como texto vazio, para não passar por ausente.
#[derive(Debug, Clone, Copy, Default)]
pub struct Headers<'a> {
    pub etag: Option<&'a str>,
    pub last_modified: Option<&'a str>,
    pub date: Option<&'a str>,
    pub content_range: Option<&'a str>,
    /// `Content-Type`.
    pub content_type: Option<&'a str>,
    /// `Content-Encoding`.
    pub encoding: Option<&'a str>,
}

impl Headers<'_> {
    /// Confere, antes do primeiro byte, se o corpo é mesmo o arquivo com este nome.
    pub fn check_content(&self, name: &str) -> Result<(), Error> {
        let content_type =
            self.content_type.and_then(|content_type| content_type.split(';').next()).unwrap_or_default().trim();
        let page = ["text/html", "application/xhtml+xml"].iter().any(|html| html.eq_ignore_ascii_case(content_type));
        if page && !has_extension(name, &["html", "htm", "xhtml"]) {
            return Err(Error::Page);
        }
        let encoding = self.encoding.unwrap_or_default().trim().to_ascii_lowercase();
        // Nome que já tem a extensão da compressão: o servidor só rotulou o que o arquivo é.
        let only_labeled = match encoding.as_str() {
            "" | "identity" => true,
            "gzip" | "x-gzip" => has_extension(name, &["gz", "tgz"]),
            "br" => has_extension(name, &["br"]),
            "zstd" => has_extension(name, &["zst"]),
            _ => false,
        };
        if only_labeled { Ok(()) } else { Err(Error::Compressed(encoding)) }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    /// O arquivo não é mais o da sonda, ou não dá para provar que é.
    Changed,
    /// O servidor respondeu outra coisa que não o intervalo pedido.
    Refused,
}

impl Validator {
    /// `Last-Modified` só vale sem `ETag` e com um `Date` pelo menos 1 segundo depois: antes
    /// disso o arquivo ainda pode mudar dentro do mesmo segundo sem a data mudar.
    pub fn strong(headers: &Headers) -> Option<Self> {
        if let Some(etag) = headers.etag {
            let is_strong = etag.len() >= 2 && etag.starts_with('"') && etag.ends_with('"');
            return is_strong.then(|| Self::Etag(etag.to_owned()));
        }
        let last = headers.last_modified?;
        let modified = httpdate::parse_http_date(last).ok()?;
        let replied_at = httpdate::parse_http_date(headers.date?).ok()?;
        let distance = replied_at.duration_since(modified).ok()?;
        (distance >= Duration::from_secs(1)).then(|| Self::LastModified(last.to_owned()))
    }

    pub fn if_range(&self) -> &str {
        match self {
            Self::Etag(value) | Self::LastModified(value) => value,
        }
    }

    fn matches(&self, headers: &Headers) -> bool {
        match self {
            Self::Etag(value) => headers.etag == Some(value),
            Self::LastModified(value) => headers.last_modified == Some(value),
        }
    }

    /// Confere uma resposta 206 antes do primeiro byte.
    pub fn judge(&self, headers: &Headers, start: u64, total: u64) -> Verdict {
        let Some(range) = headers.content_range.and_then(ContentRange::read) else {
            return Verdict::Refused;
        };
        if !self.matches(headers) || range.total != Some(total) {
            return Verdict::Changed;
        }
        if range.start != start {
            return Verdict::Refused;
        }
        Verdict::Accepted
    }
}

/// Se o servidor aceita trechos: o total e o validador, tirados da resposta 206 a `bytes=0-0`.
pub fn accepts_segments(headers: &Headers) -> Option<(u64, Validator)> {
    let range = ContentRange::read(headers.content_range?)?;
    let total = range.total.filter(|_| range.start == 0)?;
    Some((total, Validator::strong(headers)?))
}

struct ContentRange {
    start: u64,
    total: Option<u64>,
}

impl ContentRange {
    fn read(text: &str) -> Option<Self> {
        let (unit, rest) = text.trim().split_once(' ')?;
        let (range, total) = rest.split_once('/')?;
        let (start, end) = range.split_once('-')?;
        let (start, end) = (start.trim().parse().ok()?, end.trim().parse().ok()?);
        let total: Option<u64> = if total.trim() == "*" { None } else { Some(total.trim().parse().ok()?) };
        let is_consistent = unit.eq_ignore_ascii_case("bytes") && start <= end && total.is_none_or(|total| end < total);
        is_consistent.then_some(Self { start, total })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "Wed, 23 Dec 2026 10:00:00 GMT";
    const AFTER: &str = "Wed, 23 Dec 2026 10:00:01 GMT";

    fn etag(value: &str) -> Headers<'_> {
        Headers { etag: Some(value), ..Headers::default() }
    }

    fn date(last_modified: &'static str, date: Option<&'static str>) -> Headers<'static> {
        Headers { last_modified: Some(last_modified), date, ..Headers::default() }
    }

    #[test]
    fn etag_is_only_strong_with_quotes_and_without_w() {
        assert_eq!(Validator::strong(&etag("\"v1\"")), Some(Validator::Etag("\"v1\"".into())));
        for weak in ["W/\"v1\"", "v1", "\"", ""] {
            assert_eq!(Validator::strong(&etag(weak)), None, "{weak}");
        }
    }

    #[test]
    fn last_modified_is_only_strong_with_a_later_date() {
        assert_eq!(Validator::strong(&date(BEFORE, Some(AFTER))), Some(Validator::LastModified(BEFORE.into())));
        assert_eq!(Validator::strong(&date(BEFORE, Some(BEFORE))), None);
        assert_eq!(Validator::strong(&date(AFTER, Some(BEFORE))), None);
        assert_eq!(Validator::strong(&date(BEFORE, None)), None);
        assert_eq!(Validator::strong(&date("ontem", Some(AFTER))), None);
    }

    #[test]
    fn weak_etag_does_not_fall_back_to_last_modified() {
        let headers = Headers { etag: Some("W/\"v1\""), ..date(BEFORE, Some(AFTER)) };

        assert_eq!(Validator::strong(&headers), None);
    }

    #[test]
    fn probe_accepts_segments_only_with_total_and_strong_validator() {
        let with = |content_range, value| Headers { content_range: Some(content_range), ..etag(value) };

        assert_eq!(accepts_segments(&with("bytes 0-0/10", "\"a\"")).map(|(total, _)| total), Some(10));
        assert!(accepts_segments(&with("bytes 0-0/*", "\"a\"")).is_none());
        assert!(accepts_segments(&with("bytes 0-0/10", "W/\"a\"")).is_none());
        assert!(accepts_segments(&with("bytes 1-1/10", "\"a\"")).is_none());
        for malformed in ["bytes 0-0/0", "bytes */10", "itens 0-0/10", "bytes 0-0", "bytes 5-2/10", ""] {
            assert!(accepts_segments(&with(malformed, "\"a\"")).is_none(), "{malformed}");
        }
    }

    #[test]
    fn page_only_suits_a_page_name() {
        let serve =
            |content_type, name| Headers { content_type: Some(content_type), ..Headers::default() }.check_content(name);

        for content_type in ["text/html", "Text/HTML; charset=utf-8", "application/xhtml+xml"] {
            for name in ["disco.iso", "baixar", "html"] {
                assert!(matches!(serve(content_type, name), Err(Error::Page)), "{content_type} {name}");
            }
            assert!(["index.html", "a.HTM", "b.xhtml"].iter().all(|name| serve(content_type, name).is_ok()));
        }
        assert!(serve("application/octet-stream", "disco.iso").is_ok());
    }

    #[test]
    fn compression_only_suits_a_name_already_compressed() {
        let serve =
            |encoding, name| Headers { encoding: Some(encoding), ..Headers::default() }.check_content(name).is_ok();

        for (encoding, name) in
            [("gzip", "a.tar.gz"), ("X-GZip", "a.TGZ"), ("br", "a.br"), ("zstd", "a.zst"), ("identity", "a.iso")]
        {
            assert!(serve(encoding, name), "{encoding} {name}");
        }
        for (encoding, name) in
            [("gzip", "a.iso"), ("gzip", "gz"), ("br", "a.gz"), ("deflate", "a.gz"), ("gzip, br", "a.gz")]
        {
            assert!(!serve(encoding, name), "{encoding} {name}");
        }
    }

    #[test]
    fn judges_each_response_before_the_first_byte() {
        let saved = Validator::Etag("\"a\"".into());
        let judge = |content_range, value| saved.judge(&Headers { content_range, ..etag(value) }, 50, 100);

        assert_eq!(judge(Some("bytes 50-99/100"), "\"a\""), Verdict::Accepted);
        assert_eq!(judge(Some("bytes 50-79/100"), "\"a\""), Verdict::Accepted);
        assert_eq!(judge(Some("bytes 50-99/100"), "\"b\""), Verdict::Changed);
        assert_eq!(judge(Some("bytes 50-99/101"), "\"a\""), Verdict::Changed);
        assert_eq!(judge(Some("bytes 50-99/*"), "\"a\""), Verdict::Changed);
        assert_eq!(judge(Some("bytes 51-99/100"), "\"a\""), Verdict::Refused);
        assert_eq!(judge(None, "\"a\""), Verdict::Refused);
        assert_eq!(
            saved.judge(&Headers { content_range: Some("bytes 50-99/100"), ..Headers::default() }, 50, 100),
            Verdict::Changed
        );
    }
}
