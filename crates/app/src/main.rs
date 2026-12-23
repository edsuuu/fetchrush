#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{ColorImage, Context, Ui, ViewportBuilder, ViewportCommand};
use puxa_app::janela::Janela;
use puxa_motor::Tempos;

/// Antes da foto: a lista abre, os downloads engatam e a velocidade tem o que medir.
const ESPERA_DA_FOTO: Duration = Duration::from_secs(4);

struct Aplicativo {
    janela: Janela,
    foto: Option<Foto>,
}

/// `--print`: a janela fotografa a si mesma e fecha.
struct Foto {
    arquivo: PathBuf,
    quando: Instant,
    pedida: bool,
    resultado: Arc<Mutex<Result<(), String>>>,
}

impl Foto {
    fn quadro(&mut self, contexto: &Context) {
        if self.pedida {
            return;
        }
        let falta = self.quando.saturating_duration_since(Instant::now());
        if !falta.is_zero() {
            contexto.request_repaint_after(falta);
            return;
        }
        self.pedida = true;
        let (arquivo, resultado, janela) = (self.arquivo.clone(), Arc::clone(&self.resultado), contexto.clone());
        contexto.request_screenshot(move |imagem| {
            *resultado.lock().unwrap_or_else(PoisonError::into_inner) = gravar(&imagem, &arquivo);
            janela.send_viewport_cmd(ViewportCommand::Close);
        });
    }
}

fn gravar(imagem: &ColorImage, arquivo: &Path) -> Result<(), String> {
    let [largura, altura] = imagem.resolution();
    let pontos = imagem.pixels().iter().flat_map(|ponto| ponto.to_array()).collect();
    let imagem = image::RgbaImage::from_raw(largura as u32, altura as u32, pontos);
    let imagem = imagem.ok_or("a imagem da janela veio incompleta")?;
    imagem.save(arquivo).map_err(|erro| format!("{}: {erro}", arquivo.display()))
}

impl eframe::App for Aplicativo {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.janela.desenhar(ui);
        if let Some(foto) = &mut self.foto {
            foto.quadro(ui.ctx());
        }
    }

    fn on_exit(&mut self) {
        self.janela.fechar();
    }
}

fn main() -> ExitCode {
    let Err(motivo) = rodar() else { return ExitCode::SUCCESS };
    // Sem terminal, não há a quem dizer; o código de saída continua valendo.
    writeln!(std::io::stderr(), "erro: {motivo}").ok();
    ExitCode::FAILURE
}

fn rodar() -> Result<(), String> {
    let argumentos: Vec<_> = std::env::args_os().skip(1).collect();
    let arquivo = match argumentos.as_slice() {
        [] => None,
        [opcao, arquivo] if opcao == "--print" => Some(PathBuf::from(arquivo)),
        _ => return Err("uso: puxa-app [--print arquivo.png]".to_owned()),
    };
    let dados = puxa_motor::pasta_de_dados().ok_or("o sistema não diz onde guardar os dados; defina PUXA_DIR")?;
    // Se a janela fechar antes da foto, isto é o que fica.
    let resultado = Arc::new(Mutex::new(match arquivo {
        Some(_) => Err("a janela fechou antes da foto".to_owned()),
        None => Ok(()),
    }));
    let foto = arquivo.map(|arquivo| Foto {
        arquivo,
        quando: Instant::now() + ESPERA_DA_FOTO,
        pedida: false,
        resultado: Arc::clone(&resultado),
    });
    let janela = ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([760.0, 480.0])
        // Para a foto, sem tirar o foco de quem está usando o computador.
        .with_active(foto.is_none());
    let opcoes = eframe::NativeOptions { viewport: janela, ..Default::default() };
    let aberta = eframe::run_native(
        "Puxa",
        opcoes,
        Box::new(move |criacao| {
            Ok(Box::new(Aplicativo { janela: Janela::abrir(&criacao.egui_ctx, dados, Tempos::default(), true), foto }))
        }),
    );
    aberta.map_err(|erro| format!("a janela não abriu: {erro}"))?;
    let resultado = resultado.lock().unwrap_or_else(PoisonError::into_inner);
    resultado.clone()
}
