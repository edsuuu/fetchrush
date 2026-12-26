#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{ColorImage, Context, Ui, ViewportBuilder, ViewportCommand};
use fetchrush_app::window::Window;
use fetchrush_engine::Timings;

/// Antes da foto: a lista abre, os downloads engatam e a velocidade tem o que medir.
const CAPTURE_DELAY: Duration = Duration::from_secs(4);

struct Application {
    window: Window,
    capture: Option<Capture>,
}

/// `--print`: a janela fotografa a si mesma e fecha.
struct Capture {
    file: PathBuf,
    when: Instant,
    requested: bool,
    result: Arc<Mutex<Result<(), String>>>,
}

impl Capture {
    fn frame(&mut self, context: &Context) {
        if self.requested {
            return;
        }
        let wait = self.when.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            context.request_repaint_after(wait);
            return;
        }
        self.requested = true;
        let (file, result, window) = (self.file.clone(), Arc::clone(&self.result), context.clone());
        context.request_screenshot(move |image| {
            *result.lock().unwrap_or_else(PoisonError::into_inner) = save(&image, &file);
            window.send_viewport_cmd(ViewportCommand::Close);
        });
    }
}

fn save(image: &ColorImage, file: &Path) -> Result<(), String> {
    let [width, height] = image.resolution();
    let pixels = image.pixels().iter().flat_map(|pixel| pixel.to_array()).collect();
    let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels);
    let image = image.ok_or("a imagem da janela veio incompleta")?;
    image.save(file).map_err(|error| format!("{}: {error}", file.display()))
}

impl eframe::App for Application {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.window.draw(ui);
        if let Some(capture) = &mut self.capture {
            capture.frame(ui.ctx());
        }
    }

    fn on_exit(&mut self) {
        self.window.close();
    }
}

fn main() -> ExitCode {
    let Err(reason) = run() else { return ExitCode::SUCCESS };
    // Sem terminal, não há a quem dizer; o código de saída continua valendo.
    writeln!(std::io::stderr(), "erro: {reason}").ok();
    ExitCode::FAILURE
}

fn run() -> Result<(), String> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let file = match arguments.as_slice() {
        [] => None,
        [option, file] if option == "--print" => Some(PathBuf::from(file)),
        _ => return Err("uso: fetchrush-app [--print arquivo.png]".to_owned()),
    };
    let data =
        fetchrush_engine::data_folder().ok_or("o sistema não diz onde guardar os dados; defina FETCHRUSH_DIR")?;
    // Se a janela fechar antes da foto, isto é o que fica.
    let result = Arc::new(Mutex::new(match file {
        Some(_) => Err("a janela fechou antes da foto".to_owned()),
        None => Ok(()),
    }));
    let capture = file.map(|file| Capture {
        file,
        when: Instant::now() + CAPTURE_DELAY,
        requested: false,
        result: Arc::clone(&result),
    });
    let window = ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([760.0, 480.0])
        // Para a foto, sem tirar o foco de quem está usando o computador.
        .with_active(capture.is_none());
    let options = eframe::NativeOptions { viewport: window, ..Default::default() };
    let open = eframe::run_native(
        "Fetchrush",
        options,
        Box::new(move |creation| {
            Ok(Box::new(Application {
                window: Window::open(&creation.egui_ctx, data, Timings::default(), true),
                capture,
            }))
        }),
    );
    open.map_err(|error| format!("a janela não abriu: {error}"))?;
    let result = result.lock().unwrap_or_else(PoisonError::into_inner);
    result.clone()
}
