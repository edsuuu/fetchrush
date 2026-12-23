//! Números e caminhos como a pessoa lê e digita.

use std::path::{Path, PathBuf};
use std::time::Duration;

const UNIDADES: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];

/// `1536` vira `1,5 KiB`. Nunca passa de três casas antes da vírgula, para a coluna não alargar.
pub fn bytes(quantidade: u64) -> String {
    let mut valor = quantidade as f64;
    let mut unidade = 0;
    while valor >= 999.95 && unidade < UNIDADES.len() - 1 {
        valor /= 1024.0;
        unidade += 1;
    }
    if unidade == 0 {
        return format!("{quantidade} B");
    }
    format!("{valor:.1} {}", UNIDADES[unidade]).replace('.', ",")
}

pub fn velocidade(por_segundo: u64) -> String {
    format!("{}/s", bytes(por_segundo))
}

fn partes(tempo: Duration) -> (u64, u64, u64, u64) {
    let segundos = tempo.as_secs();
    (segundos / 86_400, segundos / 3600 % 24, segundos / 60 % 60, segundos % 60)
}

/// Para a coluna: `1:38`, `2:05:10`, `2 d 3 h`.
pub fn relogio(tempo: Duration) -> String {
    match partes(tempo) {
        (0, 0, minutos, segundos) => format!("{minutos}:{segundos:02}"),
        (0, horas, minutos, segundos) => format!("{horas}:{minutos:02}:{segundos:02}"),
        (dias, horas, ..) if dias < 100 => format!("{dias} d {horas} h"),
        _ => "+ de 99 d".to_owned(),
    }
}

/// Para frase e leitor de tela: `1 min 38 s`.
pub fn por_extenso(tempo: Duration) -> String {
    match partes(tempo) {
        (0, 0, 0, segundos) => format!("{segundos} s"),
        (0, 0, minutos, segundos) => format!("{minutos} min {segundos} s"),
        (0, horas, minutos, _) => format!("{horas} h {minutos} min"),
        (dias, horas, ..) => format!("{dias} d {horas} h"),
    }
}

/// Arredonda para baixo: só mostra 100% quando acabou.
pub fn porcentagem(parte: u64, total: u64) -> String {
    let inteiro = u128::from(parte.min(total)) * 100 / u128::from(total.max(1));
    format!("{inteiro}%")
}

/// A pasta da pessoa vira `~`.
pub fn caminho_curto(caminho: &Path) -> String {
    let casa = std::env::home_dir();
    let resto = casa.and_then(|casa| caminho.strip_prefix(casa).ok().map(Path::to_owned));
    match resto {
        Some(resto) if resto.as_os_str().is_empty() => "~".to_owned(),
        Some(resto) => Path::new("~").join(resto).display().to_string(),
        None => caminho.display().to_string(),
    }
}

pub fn caminho_inteiro(texto: &str) -> PathBuf {
    let caminho = Path::new(texto);
    match (std::env::home_dir(), caminho.strip_prefix("~")) {
        (Some(casa), Ok(resto)) => casa.join(resto),
        _ => caminho.to_owned(),
    }
}

/// Os motivos do motor começam em minúscula, para caber depois de "erro:".
pub fn frase(texto: &str) -> String {
    let mut letras = texto.chars();
    let primeira = letras.next().map(|letra| letra.to_uppercase().to_string()).unwrap_or_default();
    format!("{primeira}{}.", letras.as_str().trim_end_matches('.'))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn bytes_usa_virgula_e_nunca_passa_de_tres_casas_inteiras() {
        let casos = [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1,0 KiB"),
            (1536, "1,5 KiB"),
            (1000 * 1024, "1,0 MiB"),
            (3 << 30, "3,0 GiB"),
        ];
        for (quantidade, esperado) in casos {
            assert_eq!(bytes(quantidade), esperado);
        }
    }

    #[test]
    fn tempo_curto_na_coluna_e_por_extenso_na_frase() {
        let casos = [
            (0, "0:00", "0 s"),
            (98, "1:38", "1 min 38 s"),
            (7510, "2:05:10", "2 h 5 min"),
            (183_600, "2 d 3 h", "2 d 3 h"),
        ];
        for (segundos, curto, longo) in casos {
            let tempo = Duration::from_secs(segundos);
            assert_eq!((relogio(tempo).as_str(), por_extenso(tempo).as_str()), (curto, longo));
        }
    }

    #[test]
    fn porcentagem_so_chega_a_cem_no_fim() {
        assert_eq!(porcentagem(9_999, 10_000), "99%");
        assert_eq!(porcentagem(10_000, 10_000), "100%");
        assert_eq!(porcentagem(u64::MAX, u64::MAX), "100%");
        assert_eq!(porcentagem(0, 0), "0%");
    }

    #[test]
    fn a_pasta_da_pessoa_vira_til_e_volta() {
        let casa = std::env::home_dir().unwrap();
        let pasta = casa.join("Downloads").join("Vídeos");
        assert_eq!(Path::new(&caminho_curto(&pasta)), Path::new("~/Downloads/Vídeos"));
        assert_eq!(caminho_inteiro(&caminho_curto(&pasta)), pasta);
        assert_eq!(caminho_curto(&casa), "~");
        assert_eq!(caminho_inteiro("/outra"), Path::new("/outra"));
    }

    #[test]
    fn motivo_do_motor_vira_frase() {
        assert_eq!(frase("o servidor caiu"), "O servidor caiu.");
        assert_eq!(frase("é o fim."), "É o fim.");
    }
}
