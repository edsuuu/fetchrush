use std::borrow::Cow;
use std::path::Path;

use percent_encoding::{percent_decode, percent_decode_str};

use super::estado::Categoria;

/// Cabe em qualquer sistema de arquivos mesmo com ` (999)` e `.puxa` no fim.
const TETO_EM_BYTES: usize = 200;

/// Extensão maior que isto não é extensão: é um nome longo com ponto no meio.
const TETO_DA_EXTENSAO: usize = 20;

/// Nome do arquivo de uma resposta: o que o servidor sugere em `Content-Disposition` ou, sem ele, o
/// fim do endereço. Sempre um componente só, que serve em qualquer sistema.
pub fn escolher(disposicao: Option<&[u8]>, caminho_da_url: &str) -> String {
    let sugerido = disposicao.and_then(|valor| sugestao(&texto(valor)));
    let ultimo = caminho_da_url.rsplit('/').next().unwrap_or_default();
    seguro(&sugerido.unwrap_or_else(|| texto(&Cow::from(percent_decode_str(ultimo)))))
}

/// `filename*` vence `filename`: é o que carrega acento sem ambiguidade (RFC 6266).
fn sugestao(disposicao: &str) -> Option<String> {
    let parametros = parametros(disposicao);
    let valor = |nome: &str| parametros.iter().find(|(chave, _)| chave == nome).map(|(_, valor)| valor.as_str());
    let estendido = valor("filename*").and_then(|valor| valor.splitn(3, '\'').nth(2));
    let estendido = estendido.map(|valor| texto(&Cow::from(percent_decode(valor.as_bytes()))));
    let sugestoes = [estendido, valor("filename").map(str::to_owned)];
    sugestoes.into_iter().flatten().find(|nome| !nome.trim().is_empty())
}

/// Separa `nome=valor` pelos `;` que estão fora de aspas.
fn parametros(cabecalho: &str) -> Vec<(String, String)> {
    let mut partes = Vec::new();
    let (mut parte, mut entre_aspas, mut escapada) = (String::new(), false, false);
    for letra in cabecalho.chars() {
        match letra {
            _ if escapada => {
                parte.push(letra);
                escapada = false;
            }
            '\\' if entre_aspas => escapada = true,
            '"' => entre_aspas = !entre_aspas,
            ';' if !entre_aspas => partes.push(std::mem::take(&mut parte)),
            _ => parte.push(letra),
        }
    }
    partes.push(parte);
    let separados = partes.iter().filter_map(|parte| parte.split_once('='));
    separados.map(|(nome, valor)| (nome.trim().to_ascii_lowercase(), valor.trim().to_owned())).collect()
}

/// UTF-8 e, se não for, Latin-1, que é o que servidor antigo manda.
fn texto(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|byte| char::from(*byte)).collect(), str::to_owned)
}

/// Nada que venha da rede sai da pasta escolhida: separador vira `_`, e nome que o sistema
/// entende como outra coisa (`..`, vazio, `CON`) deixa de ser esse nome.
fn seguro(nome: &str) -> String {
    let limpo: String = nome
        .chars()
        .map(|letra| if letra.is_control() || r#"/\:*?"<>|"#.contains(letra) { '_' } else { letra })
        .collect();
    let limpo = encurtar(sem_sobra_no_fim(limpo.trim_start()));
    let limpo = sem_sobra_no_fim(&limpo);
    if limpo.is_empty() {
        return "download".to_owned();
    }
    // Ponto na frente esconde o arquivo e, na pasta do usuário, pode virar configuração do terminal.
    if let Some(resto) = limpo.strip_prefix('.') {
        return format!("_{resto}");
    }
    if reservado_no_windows(limpo) { format!("_{limpo}") } else { limpo.to_owned() }
}

/// O Windows tira ponto e espaço do fim por conta própria, e o arquivo sairia com outro nome.
fn sem_sobra_no_fim(nome: &str) -> &str {
    nome.trim_end_matches(|letra: char| letra == '.' || letra.is_whitespace())
}

/// Corta o meio e mantém a extensão, que diz a categoria e o programa que abre.
fn encurtar(nome: &str) -> String {
    if nome.len() <= TETO_EM_BYTES {
        return nome.to_owned();
    }
    let fim = extensao(nome).map(|fim| format!(".{fim}")).filter(|fim| fim.len() <= TETO_DA_EXTENSAO);
    let fim = fim.unwrap_or_default();
    format!("{}{fim}", &nome[..nome.floor_char_boundary(TETO_EM_BYTES - fim.len())])
}

/// `CON` abre o console, e `CON.txt` também.
fn reservado_no_windows(nome: &str) -> bool {
    let raiz = nome.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numerado = ["COM", "LPT"].iter().find_map(|porta| raiz.strip_prefix(porta));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&raiz.as_str())
        || numerado.is_some_and(|numero| numero.chars().count() == 1 && "123456789¹²³".contains(numero))
}

fn extensao(nome: &str) -> Option<&str> {
    Path::new(nome).extension()?.to_str()
}

pub fn tem_extensao(nome: &str, extensoes: &[impl AsRef<str>]) -> bool {
    let igual = |fim: &str| extensoes.iter().any(|uma| uma.as_ref().trim_start_matches('.').eq_ignore_ascii_case(fim));
    extensao(nome).is_some_and(igual)
}

/// A primeira categoria que aceita a extensão do arquivo.
pub fn categoria<'a>(nome: &str, categorias: &'a [Categoria]) -> Option<&'a Categoria> {
    categorias.iter().find(|categoria| tem_extensao(nome, &categoria.extensoes))
}

/// `nome.ext`, `nome (1).ext`, `nome (2).ext`...
pub fn numerado(nome: &str, numero: u32) -> String {
    if numero == 0 {
        return nome.to_owned();
    }
    let raiz = Path::new(nome).file_stem().and_then(|raiz| raiz.to_str());
    match (raiz, extensao(nome)) {
        (Some(raiz), Some(extensao)) => format!("{raiz} ({numero}).{extensao}"),
        _ => format!("{nome} ({numero})"),
    }
}

#[cfg(test)]
mod testes {
    use std::path::Component;

    use super::*;

    fn da_url(caminho: &str) -> String {
        escolher(None, caminho)
    }

    fn sugerido(disposicao: &str) -> String {
        escolher(Some(disposicao.as_bytes()), "/da-url.bin")
    }

    #[test]
    fn nome_da_url_e_sempre_um_componente_so() {
        assert_eq!(da_url("/pasta/big%20buck%20bunny.mp4"), "big buck bunny.mp4");
        assert_eq!(da_url("/x/..%2F..%2Fetc%2Fpasswd"), "_._.._etc_passwd");
        assert_eq!(da_url("/x/C%3A%5Cx"), "C__x");
        for vazio in ["/", "/x/", "/x/..", "/x/%20.%20"] {
            assert_eq!(da_url(vazio), "download", "{vazio}");
        }
    }

    #[test]
    fn criterio_17_nome_vindo_da_rede_nunca_sai_da_pasta() {
        let longo = "ã".repeat(300);
        let nomes = [
            "../../x", "/etc/x", r"C:\x", r"..\..\x", "C:x", "x:fluxo", "CON", "con.txt", "NUL .zip", "LPT1", "COM¹",
            "..", ".", "", "   ", ".zshenv", "a\0b", "a\r\nb", "x. . ", &longo,
        ];
        for nome in nomes {
            let codificado = percent_encoding::utf8_percent_encode(nome, percent_encoding::NON_ALPHANUMERIC);
            for limpo in [
                da_url(&format!("/{codificado}")),
                sugerido(&format!("attachment; filename=\"{}\"", nome.replace('\\', r"\\"))),
                sugerido(&format!("attachment; filename*=UTF-8''{codificado}")),
            ] {
                let componentes: Vec<_> = Path::new(&limpo).components().collect();
                assert!(matches!(componentes[..], [Component::Normal(unico)] if unico == limpo.as_str()), "{limpo:?}");
                assert!(!limpo.contains(['/', '\\', ':', '\0', '\n']), "{limpo:?}");
                assert!(limpo.len() <= 201 && !limpo.starts_with('.') && !limpo.ends_with(['.', ' ']), "{limpo:?}");
                assert!(!reservado_no_windows(&limpo), "{limpo:?}");
            }
        }
    }

    #[test]
    fn nome_reservado_do_windows_ganha_prefixo_e_parecido_nao() {
        for (nome, esperado) in [
            ("CON", "_CON"),
            ("aux.tar.gz", "_aux.tar.gz"),
            ("com9.zip", "_com9.zip"),
            ("COM10.zip", "COM10.zip"),
            ("CONTRATO.pdf", "CONTRATO.pdf"),
            ("lpt.txt", "lpt.txt"),
        ] {
            assert_eq!(da_url(&format!("/{nome}")), esperado);
        }
    }

    #[test]
    fn nome_longo_perde_o_meio_e_mantem_a_extensao() {
        let com_extensao = da_url(&format!("/{}.zip", "ã".repeat(300)));
        assert!(com_extensao.ends_with("ã.zip") && com_extensao.len() == 200, "{com_extensao}");
        assert_eq!(da_url(&format!("/a.{}", "b".repeat(300))).len(), 200);
        assert_eq!(da_url(&format!("/{}", "ã".repeat(300))).len(), 200);
    }

    #[test]
    fn content_disposition_vence_a_url() {
        for (disposicao, esperado) in [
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
            assert_eq!(sugerido(disposicao), esperado, "{disposicao}");
        }
        assert_eq!(escolher(Some(b"attachment; filename=a\xE7\xE3o.zip"), "/x"), "ação.zip", "Latin-1 cru");
    }

    #[test]
    fn categoria_sai_da_extensao_sem_ligar_para_maiusculas() {
        let minha = Categoria { nome: "Legendas".into(), extensoes: vec![".SRT".into()], pasta: "legendas".into() };
        let categorias: Vec<_> = Categoria::padrao().into_iter().chain([minha]).collect();
        let nome = |arquivo| categoria(arquivo, &categorias).map(|categoria| categoria.nome.as_str());

        assert_eq!(nome("dados.zip"), Some("Compactados"));
        assert_eq!(nome("blender-5.0-linux-x64.tar.XZ"), Some("Compactados"));
        assert_eq!(nome("filme.srt"), Some("Legendas"));
        assert_eq!([nome("zip"), nome("LEIAME"), nome("x.desconhecida")], [None; 3]);
    }

    #[test]
    fn numero_entra_antes_da_extensao() {
        assert_eq!(numerado("nome.ext", 0), "nome.ext");
        assert_eq!(numerado("nome.ext", 1), "nome (1).ext");
        assert_eq!(numerado("LEIAME", 2), "LEIAME (2)");
    }
}
