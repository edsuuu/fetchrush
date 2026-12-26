//! Números e caminhos como a pessoa lê e digita.

use std::path::{Path, PathBuf};
use std::time::Duration;

const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];

/// `1536` vira `1,5 KiB`. Nunca passa de três casas antes da vírgula, para a coluna não alargar.
pub fn bytes(size: u64) -> String {
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{size} B");
    }
    format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
}

pub fn speed(per_second: u64) -> String {
    format!("{}/s", bytes(per_second))
}

fn parts(time: Duration) -> (u64, u64, u64, u64) {
    let seconds = time.as_secs();
    (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60)
}

/// Para a coluna: `1:38`, `2:05:10`, `2 d 3 h`.
pub fn clock(time: Duration) -> String {
    match parts(time) {
        (0, 0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (0, hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
        (days, hours, ..) if days < 100 => format!("{days} d {hours} h"),
        _ => "+ de 99 d".to_owned(),
    }
}

/// Para frase e leitor de tela: `1 min 38 s`.
pub fn in_words(time: Duration) -> String {
    match parts(time) {
        (0, 0, 0, seconds) => format!("{seconds} s"),
        (0, 0, minutes, seconds) => format!("{minutes} min {seconds} s"),
        (0, hours, minutes, _) => format!("{hours} h {minutes} min"),
        (days, hours, ..) => format!("{days} d {hours} h"),
    }
}

/// Arredonda para baixo: só mostra 100% quando acabou.
pub fn percent(part: u64, total: u64) -> String {
    let whole = u128::from(part.min(total)) * 100 / u128::from(total.max(1));
    format!("{whole}%")
}

/// A pasta da pessoa vira `~`.
pub fn short_path(path: &Path) -> String {
    let home = std::env::home_dir();
    let rest = home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned));
    match rest {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

pub fn full_path(text: &str) -> PathBuf {
    let path = Path::new(text);
    match (std::env::home_dir(), path.strip_prefix("~")) {
        (Some(home), Ok(rest)) => home.join(rest),
        _ => path.to_owned(),
    }
}

/// Os motivos do motor começam em minúscula, para caber depois de "erro:".
pub fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|letter| letter.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_uses_comma_and_never_exceeds_three_integer_digits() {
        let cases = [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1,0 KiB"),
            (1536, "1,5 KiB"),
            (1000 * 1024, "1,0 MiB"),
            (3 << 30, "3,0 GiB"),
        ];
        for (size, expected) in cases {
            assert_eq!(bytes(size), expected);
        }
    }

    #[test]
    fn time_short_in_the_column_and_in_words_in_the_sentence() {
        let cases = [
            (0, "0:00", "0 s"),
            (98, "1:38", "1 min 38 s"),
            (7510, "2:05:10", "2 h 5 min"),
            (183_600, "2 d 3 h", "2 d 3 h"),
        ];
        for (seconds, short, long) in cases {
            let time = Duration::from_secs(seconds);
            assert_eq!((clock(time).as_str(), in_words(time).as_str()), (short, long));
        }
    }

    #[test]
    fn percent_only_reaches_a_hundred_at_the_end() {
        assert_eq!(percent(9_999, 10_000), "99%");
        assert_eq!(percent(10_000, 10_000), "100%");
        assert_eq!(percent(u64::MAX, u64::MAX), "100%");
        assert_eq!(percent(0, 0), "0%");
    }

    #[test]
    fn home_folder_becomes_tilde_and_back() {
        let home = std::env::home_dir().unwrap();
        let folder = home.join("Downloads").join("Vídeos");
        assert_eq!(Path::new(&short_path(&folder)), Path::new("~/Downloads/Vídeos"));
        assert_eq!(full_path(&short_path(&folder)), folder);
        assert_eq!(short_path(&home), "~");
        assert_eq!(full_path("/outra"), Path::new("/outra"));
    }

    #[test]
    fn engine_reason_becomes_a_sentence() {
        assert_eq!(sentence("o servidor caiu"), "O servidor caiu.");
        assert_eq!(sentence("é o fim."), "É o fim.");
    }
}
