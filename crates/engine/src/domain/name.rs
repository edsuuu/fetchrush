use std::borrow::Cow;
use std::path::Path;

use percent_encoding::{percent_decode, percent_decode_str};

use super::state::Category;

/// Cabe em qualquer sistema de arquivos mesmo com ` (999)` e `.fetchrush` no fim.
const MAX_BYTES: usize = 200;

/// Extensão maior que isto não é extensão: é um nome longo com ponto no meio.
const MAX_EXTENSION: usize = 20;

/// Nome do arquivo de uma resposta: o que o servidor sugere em `Content-Disposition` ou, sem ele, o
/// fim do endereço. Sempre um componente só, que serve em qualquer sistema.
pub fn choose(disposition: Option<&[u8]>, url_path: &str) -> String {
    let suggested = disposition.and_then(|value| suggestion(&text(value)));
    let last = url_path.rsplit('/').next().unwrap_or_default();
    safe(&suggested.unwrap_or_else(|| text(&Cow::from(percent_decode_str(last)))))
}

/// `filename*` vence `filename`: é o que carrega acento sem ambiguidade (RFC 6266).
fn suggestion(disposition: &str) -> Option<String> {
    let parameters = parameters(disposition);
    let value = |name: &str| parameters.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let extended = value("filename*").and_then(|value| value.splitn(3, '\'').nth(2));
    let extended = extended.map(|value| text(&Cow::from(percent_decode(value.as_bytes()))));
    let suggestions = [extended, value("filename").map(str::to_owned)];
    suggestions.into_iter().flatten().find(|name| !name.trim().is_empty())
}

/// Separa `name=value` pelos `;` que estão fora de aspas.
fn parameters(header: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let (mut part, mut in_quotes, mut escaped) = (String::new(), false, false);
    for letter in header.chars() {
        match letter {
            _ if escaped => {
                part.push(letter);
                escaped = false;
            }
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => parts.push(std::mem::take(&mut part)),
            _ => part.push(letter),
        }
    }
    parts.push(part);
    let separated = parts.iter().filter_map(|part| part.split_once('='));
    separated.map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned())).collect()
}

/// UTF-8 e, se não for, Latin-1, que é o que servidor antigo manda.
fn text(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|byte| char::from(*byte)).collect(), str::to_owned)
}

/// Nada que venha da rede sai da pasta escolhida: separador vira `_`, e nome que o sistema
/// entende como outra coisa (`..`, vazio, `CON`) deixa de ser esse nome.
fn safe(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|letter| if letter.is_control() || r#"/\:*?"<>|"#.contains(letter) { '_' } else { letter })
        .collect();
    let clean = shorten(trim_end(clean.trim_start()));
    let clean = trim_end(&clean);
    if clean.is_empty() {
        return "download".to_owned();
    }
    // Ponto na frente esconde o arquivo e, na pasta do usuário, pode virar configuração do terminal.
    if let Some(rest) = clean.strip_prefix('.') {
        return format!("_{rest}");
    }
    if reserved_on_windows(clean) { format!("_{clean}") } else { clean.to_owned() }
}

/// O Windows tira ponto e espaço do fim por conta própria, e o arquivo sairia com outro nome.
fn trim_end(name: &str) -> &str {
    name.trim_end_matches(|letter: char| letter == '.' || letter.is_whitespace())
}

/// Corta o meio e mantém a extensão, que diz a categoria e o programa que abre.
fn shorten(name: &str) -> String {
    if name.len() <= MAX_BYTES {
        return name.to_owned();
    }
    let end = extension(name).map(|end| format!(".{end}")).filter(|end| end.len() <= MAX_EXTENSION);
    let end = end.unwrap_or_default();
    format!("{}{end}", &name[..name.floor_char_boundary(MAX_BYTES - end.len())])
}

/// `CON` abre o console, e `CON.txt` também.
fn reserved_on_windows(name: &str) -> bool {
    let root = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let port_number = ["COM", "LPT"].iter().find_map(|port| root.strip_prefix(port));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&root.as_str())
        || port_number.is_some_and(|number| number.chars().count() == 1 && "123456789¹²³".contains(number))
}

fn extension(name: &str) -> Option<&str> {
    Path::new(name).extension()?.to_str()
}

pub fn has_extension(name: &str, extensions: &[impl AsRef<str>]) -> bool {
    let same = |end: &str| extensions.iter().any(|one| one.as_ref().trim_start_matches('.').eq_ignore_ascii_case(end));
    extension(name).is_some_and(same)
}

/// A primeira categoria que aceita a extensão do arquivo.
pub fn category<'a>(name: &str, categories: &'a [Category]) -> Option<&'a Category> {
    categories.iter().find(|category| has_extension(name, &category.extensions))
}

/// `name.ext`, `name (1).ext`, `name (2).ext`...
pub fn numbered(name: &str, number: u32) -> String {
    if number == 0 {
        return name.to_owned();
    }
    let root = Path::new(name).file_stem().and_then(|root| root.to_str());
    match (root, extension(name)) {
        (Some(root), Some(extension)) => format!("{root} ({number}).{extension}"),
        _ => format!("{name} ({number})"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Component;

    use super::*;

    fn from_url(path: &str) -> String {
        choose(None, path)
    }

    fn suggested(disposition: &str) -> String {
        choose(Some(disposition.as_bytes()), "/da-url.bin")
    }

    #[test]
    fn name_from_the_url_is_always_a_single_component() {
        assert_eq!(from_url("/pasta/big%20buck%20bunny.mp4"), "big buck bunny.mp4");
        assert_eq!(from_url("/x/..%2F..%2Fetc%2Fpasswd"), "_._.._etc_passwd");
        assert_eq!(from_url("/x/C%3A%5Cx"), "C__x");
        for empty in ["/", "/x/", "/x/..", "/x/%20.%20"] {
            assert_eq!(from_url(empty), "download", "{empty}");
        }
    }

    #[test]
    fn criterion_17_name_from_the_network_never_leaves_the_folder() {
        let long = "ã".repeat(300);
        let names = [
            "../../x", "/etc/x", r"C:\x", r"..\..\x", "C:x", "x:fluxo", "CON", "con.txt", "NUL .zip", "LPT1", "COM¹",
            "..", ".", "", "   ", ".zshenv", "a\0b", "a\r\nb", "x. . ", &long,
        ];
        for name in names {
            let encoded = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
            for clean in [
                from_url(&format!("/{encoded}")),
                suggested(&format!("attachment; filename=\"{}\"", name.replace('\\', r"\\"))),
                suggested(&format!("attachment; filename*=UTF-8''{encoded}")),
            ] {
                let components: Vec<_> = Path::new(&clean).components().collect();
                assert!(matches!(components[..], [Component::Normal(only)] if only == clean.as_str()), "{clean:?}");
                assert!(!clean.contains(['/', '\\', ':', '\0', '\n']), "{clean:?}");
                assert!(clean.len() <= 201 && !clean.starts_with('.') && !clean.ends_with(['.', ' ']), "{clean:?}");
                assert!(!reserved_on_windows(&clean), "{clean:?}");
            }
        }
    }

    #[test]
    fn windows_reserved_name_gets_a_prefix_and_a_similar_one_does_not() {
        for (name, expected) in [
            ("CON", "_CON"),
            ("aux.tar.gz", "_aux.tar.gz"),
            ("com9.zip", "_com9.zip"),
            ("COM10.zip", "COM10.zip"),
            ("CONTRATO.pdf", "CONTRATO.pdf"),
            ("lpt.txt", "lpt.txt"),
        ] {
            assert_eq!(from_url(&format!("/{name}")), expected);
        }
    }

    #[test]
    fn long_name_loses_the_middle_and_keeps_the_extension() {
        let shortened = from_url(&format!("/{}.zip", "ã".repeat(300)));
        assert!(shortened.ends_with("ã.zip") && shortened.len() == 200, "{shortened}");
        assert_eq!(from_url(&format!("/a.{}", "b".repeat(300))).len(), 200);
        assert_eq!(from_url(&format!("/{}", "ã".repeat(300))).len(), 200);
    }

    #[test]
    fn content_disposition_beats_the_url() {
        for (disposition, expected) in [
            ("attachment; filename=\"a b.zip\"", "a b.zip"),
            ("attachment;FileName=simples.zip", "simples.zip"),
            ("attachment; filename=\"a;b \\\"c\\\".zip\"; size=10", "a;b _c_.zip"),
            ("attachment; filename=\"plano.zip\"; filename*=UTF-8''a%C3%A7%C3%A3o.zip", "ação.zip"),
            ("attachment; filename*=iso-8859-1'pt'a%E7%E3o.zip", "ação.zip"),
            ("attachment; filename=\"ação.zip\"", "ação.zip"),
            ("attachment; filename=\"\"", "da-url.bin"),
            ("attachment; filename*=torto; filename=certo.zip", "certo.zip"),
            ("inline", "da-url.bin"),
            ("", "da-url.bin"),
        ] {
            assert_eq!(suggested(disposition), expected, "{disposition}");
        }
        assert_eq!(choose(Some(b"attachment; filename=a\xE7\xE3o.zip"), "/x"), "ação.zip", "Latin-1 cru");
    }

    #[test]
    fn category_comes_from_the_extension_ignoring_case() {
        let own = Category { name: "Legendas".into(), extensions: vec![".SRT".into()], folder: "legendas".into() };
        let categories: Vec<_> = Category::defaults().into_iter().chain([own]).collect();
        let name = |file| category(file, &categories).map(|category| category.name.as_str());

        assert_eq!(name("dados.zip"), Some("Compactados"));
        assert_eq!(name("blender-5.0-linux-x64.tar.XZ"), Some("Compactados"));
        assert_eq!(name("filme.srt"), Some("Legendas"));
        assert_eq!([name("zip"), name("LEIAME"), name("x.desconhecida")], [None; 3]);
    }

    #[test]
    fn number_goes_before_the_extension() {
        assert_eq!(numbered("nome.ext", 0), "nome.ext");
        assert_eq!(numbered("nome.ext", 1), "nome (1).ext");
        assert_eq!(numbered("LEIAME", 2), "LEIAME (2)");
    }
}
