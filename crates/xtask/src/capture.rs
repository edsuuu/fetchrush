use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use fetchrush_engine::domain::state::Theme;
use fetchrush_engine::{Service, Timings};
use fetchrush_faults::{Mode, Server, generate};
use tokio::process::Command;

use crate::{Outcome, binary, cargo, succeed, temporary_folder};

const BUILD: Duration = Duration::from_secs(60 * 60);
const WINDOW: Duration = Duration::from_secs(30);

/// As imagens conferidas por `crates/app/tests/images.rs` que a página também mostra, e o nome lá.
const SCREENS: [(&str, &str); 5] = [
    ("list", "window"),
    ("add", "screen-add"),
    ("queues", "screen-queues"),
    ("categories", "screen-categories"),
    ("settings", "screen-settings"),
];

pub async fn capture(root: &Path) -> Outcome {
    let media = root.join("site/media");
    for (screen, name) in SCREENS {
        for theme in ["dark", "light"] {
            let checked = root.join(format!("docs/evidence/design/app-{screen}-{theme}-1100.png"));
            fs::copy(checked, media.join(format!("{name}-{theme}.png")))?;
        }
    }

    succeed(cargo(root).args(["build", "--locked", "-p", "fetchrush-cli", "-p", "fetchrush-app"]), BUILD).await?;
    let server = Server::in_range();
    let publish = |name: &str, mib: usize, rate_kib: Option<u64>, ignore_range| {
        let mode = Mode {
            content: generate(1, mib << 20),
            rate: rate_kib.map(|kib| kib << 10),
            ignore_range,
            ..Mode::default()
        };
        server.publish(&format!("/{name}"), mode);
        server.url(&format!("/{name}"))
    };
    let ready = publish("inkscape-1.5.dmg", 12, None, false);
    let running = [
        publish("ubuntu-26.04-desktop-arm64.iso", 96, Some(1400), false),
        publish("blender-5.0-linux-x64.tar.xz", 48, Some(500), false),
        publish("acervo-de-mapas-1970.zip", 24, Some(900), true),
    ];
    // A janela de verdade sai do tamanho da tela em que ela abre: fica como prova, não vai para a página.
    for (theme, name) in [(Theme::Dark, "window-dark.png"), (Theme::Light, "window-light.png")] {
        photograph(root, &ready, &running, theme, &root.join("docs/evidence/design").join(name)).await?;
        println!("gravada: docs/evidence/design/{name}");
    }
    Ok(())
}

async fn photograph(root: &Path, ready: &str, running: &[String], theme: Theme, image: &Path) -> Outcome {
    let temporary = temporary_folder()?;
    let (data, downloads) = (temporary.path().join("data"), temporary.path().join("Downloads"));
    {
        let service = Service::open(&data, Timings::default())?;
        let settings = service.snapshot().settings;
        service.set_settings(fetchrush_engine::domain::state::Settings { theme, ..settings })?;
    }
    let fetchrush = |command: &str| {
        let mut fetchrush = Command::new(binary(root, "debug", "fetchrush"));
        fetchrush.arg(command).arg("-o").arg(&downloads).env("FETCHRUSH_DIR", &data).stdout(Stdio::null());
        fetchrush
    };
    succeed(fetchrush("download").arg(ready), WINDOW).await?;
    succeed(fetchrush("add").args(running), WINDOW).await?;

    // Sem isto, uma foto velha passaria por nova.
    if image.try_exists()? {
        fs::remove_file(image)?;
    }
    let mut window = Command::new(binary(root, "debug", "fetchrush-app"));
    succeed(window.arg("--print").arg(image).env("FETCHRUSH_DIR", &data), WINDOW).await?;
    if fs::metadata(image)?.len() == 0 {
        return Err("a imagem da janela saiu vazia".into());
    }
    Ok(())
}
