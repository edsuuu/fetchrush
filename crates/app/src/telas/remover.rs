use eframe::egui::{RichText, Ui};
use puxa_motor::dominio::estado::{Download, Situacao};

use super::{dialogo, lista};
use crate::componentes::{caixa, linha_de_texto};
use crate::ponte::Pedido;
use crate::tema::{self, Tokens};
use crate::{formato, icones};

/// Devolve se o diálogo terminou.
pub fn desenhar(
    ui: &Ui,
    tokens: &Tokens,
    escolhidos: &[&Download],
    apagar_parcial: &mut bool,
    pedidos: &mut Vec<Pedido>,
) -> bool {
    // Quem estava selecionado pode ter saído da lista com o diálogo aberto.
    let Some(primeiro) = escolhidos.first() else { return true };
    let concluido = |download: &&&Download| matches!(download.situacao, Situacao::Concluido { .. });
    let concluidos = escolhidos.iter().filter(concluido).count();
    let pela_metade = escolhidos.len() - concluidos;
    let titulo = match escolhidos.len() {
        1 => "Remover da lista?".to_owned(),
        quantos => format!("Remover {quantos} da lista?"),
    };
    let (terminou, fechar) = dialogo::abrir(ui, tokens, &titulo, 460.0, |ui| {
        if escolhidos.len() == 1 {
            linha_de_texto(ui, &lista::nome_mostrado(primeiro), tema::enfase(), tokens.texto);
            ui.add_space(8.0);
        }
        let explicacao = match (pela_metade, concluidos) {
            (0, 1) => "O arquivo baixado continua na pasta.",
            (0, _) => "Os arquivos baixados continuam na pasta.",
            (_, 0) => "O download para e não dá para retomar depois.",
            _ => "Os downloads pela metade param e não dá para retomar depois. Os concluídos continuam na pasta.",
        };
        ui.label(RichText::new(explicacao).color(tokens.texto_2));
        if pela_metade > 0 {
            ui.add_space(12.0);
            let baixados = escolhidos.iter().filter(|download| !concluido(download)).map(|download| download.baixados);
            let texto = format!("Apagar também o que já baixou ({})", formato::bytes(baixados.sum()));
            caixa(ui, tokens, apagar_parcial, &texto);
        }
        ui.add_space(24.0);
        let (remover, cancelar) = dialogo::botoes(ui, tokens, icones::REMOVER, "Remover", true);
        if remover {
            let ids = escolhidos.iter().map(|download| download.id).collect();
            pedidos.push(Pedido::Remover { ids, apagar_parcial: *apagar_parcial });
        }
        remover || cancelar
    });
    terminou || fechar
}
