//! Filas e agenda: quantos por vez, iniciar, parar e o horário.

use eframe::egui::{Id, Key, Modifiers, Ui};
use puxa_motor::dominio::agenda::Agenda;
use puxa_motor::dominio::estado::{Download, FILA_PRINCIPAL, Fila};
use puxa_motor::{NaiveDate, NaiveTime};

use super::dialogo::{self, Acao, nota, rotulo};
use crate::componentes::{Aba, Peso, aba, botao, caixa, entrada, entrada_de, opcao};
use crate::ponte::{Pedido, Retrato};
use crate::tema::{self, Tokens};
use crate::{formato, icones};

const SIMULTANEOS: std::ops::RangeInclusive<usize> = 1..=8;

/// O rascunho da fila aberta no formulário.
#[derive(Default)]
pub struct Filas {
    /// `None` é uma fila nova.
    atual: Option<String>,
    nome: String,
    simultaneos: String,
    agendar: bool,
    inicio: String,
    parada: String,
    uma_vez: bool,
    dia: String,
    /// O pedido de salvar ou remover saiu e a resposta não chegou.
    esperando: Option<Acao>,
    resultado: Option<Result<String, String>>,
    /// Remover pede um segundo clique.
    confirmando: bool,
}

fn horario(texto: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(texto.trim(), "%H:%M").ok()
}

impl Filas {
    pub fn de(fila: &Fila) -> Self {
        let agenda = fila.agenda;
        let hora = |hora: NaiveTime| hora.format("%H:%M").to_string();
        Self {
            atual: Some(fila.nome.clone()),
            nome: fila.nome.clone(),
            simultaneos: fila.simultaneos.to_string(),
            agendar: agenda.is_some(),
            inicio: agenda.map_or_else(String::new, |agenda| hora(agenda.inicio)),
            parada: agenda.and_then(|agenda| agenda.parada).map_or_else(String::new, hora),
            uma_vez: agenda.is_some_and(|agenda| agenda.dia.is_some()),
            dia: agenda
                .and_then(|agenda| agenda.dia)
                .map_or_else(String::new, |dia| dia.format("%d/%m/%Y").to_string()),
            ..Self::default()
        }
    }

    fn nova() -> Self {
        Self { simultaneos: "3".to_owned(), ..Self::default() }
    }

    /// A fila como vai para o serviço, ou o que falta corrigir.
    fn montar(&self, filas: &[Fila]) -> Result<Fila, String> {
        let nome = self.atual.clone().unwrap_or_else(|| self.nome.trim().to_owned());
        if nome.is_empty() {
            return Err("Dê um nome à fila.".to_owned());
        }
        if self.atual.is_none() && filas.iter().any(|fila| fila.nome == nome) {
            return Err(format!("Já existe uma fila chamada {nome}."));
        }
        let simultaneos = self.simultaneos.trim().parse().ok().filter(|quantos| SIMULTANEOS.contains(quantos));
        let Some(simultaneos) = simultaneos else {
            return Err("Ao mesmo tempo: um número de 1 a 8.".to_owned());
        };
        let ligada = filas.iter().find(|fila| fila.nome == nome).is_none_or(|fila| fila.ligada);
        let agenda = if self.agendar { Some(self.agenda()?) } else { None };
        Ok(Fila { nome, simultaneos, ligada, agenda })
    }

    fn agenda(&self) -> Result<Agenda, String> {
        let Some(inicio) = horario(&self.inicio) else {
            return Err("Início: escreva a hora como 03:00.".to_owned());
        };
        let parada = match self.parada.trim() {
            "" => None,
            texto => Some(horario(texto).ok_or("Parada: escreva a hora como 06:00, ou deixe vazio.")?),
        };
        if parada == Some(inicio) {
            return Err("O início e a parada são iguais.".to_owned());
        }
        let dia = if self.uma_vez {
            let dia = NaiveDate::parse_from_str(self.dia.trim(), "%d/%m/%Y");
            Some(dia.map_err(|_| "Dia: escreva a data como 31/12/2026.")?)
        } else {
            None
        };
        Ok(Agenda { inicio, parada, dia })
    }

    /// Devolve se o diálogo fechou.
    pub fn desenhar(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        resposta: Option<&Result<u64, String>>,
        retrato: &Retrato,
        pedidos: &mut Vec<Pedido>,
    ) -> bool {
        self.receber(resposta, &retrato.estado.filas);
        let esc = ui.input_mut(|entrada| entrada.consume_key(Modifiers::NONE, Key::Escape));
        let (fechou, _) = dialogo::abrir(ui, tokens, "Filas e agenda", 640.0, |ui| {
            dialogo::corpo(ui, |ui| {
                dialogo::em_duas_colunas(
                    ui,
                    tokens,
                    "Filas",
                    self,
                    |ui, tela| tela.lista(ui, tokens, retrato),
                    |ui, tela| tela.formulario(ui, tokens, retrato, pedidos),
                );
            });
            self.rodape(ui, tokens, retrato, pedidos)
        });
        esc || fechou
    }

    fn receber(&mut self, resposta: Option<&Result<u64, String>>, filas: &[Fila]) {
        let (Some(acao), Some(resposta)) = (self.esperando, resposta) else { return };
        self.esperando = None;
        if let Err(motivo) = resposta {
            self.resultado = Some(Err(formato::frase(motivo)));
            return;
        }
        if acao == Acao::Remover {
            if let Some(principal) = filas.iter().find(|fila| fila.nome == FILA_PRINCIPAL) {
                *self = Self::de(principal);
            }
            self.resultado = Some(Ok("Fila removida. Os downloads dela foram para a Principal.".to_owned()));
            return;
        }
        self.atual = Some(self.atual.take().unwrap_or_else(|| self.nome.trim().to_owned()));
        self.resultado = Some(Ok("Fila salva.".to_owned()));
    }

    fn lista(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato) {
        for fila in &retrato.estado.filas {
            let da_fila = |download: &&Download| download.fila.as_ref() == Some(&fila.nome);
            let quantos = retrato.estado.downloads.iter().filter(da_fila).count();
            let (icone, texto) = match fila.ligada {
                true => (icones::FILA, fila.nome.clone()),
                false => (icones::PAUSADO, format!("{} (parada)", fila.nome)),
            };
            let escolhida = self.atual.as_ref() == Some(&fila.nome);
            let dados = Aba { icone, cor: tokens.texto_2, texto: &texto, quantos, escolhida, so_icone: false };
            if aba(ui, tokens, &dados).clicked() {
                *self = Self::de(fila);
            }
        }
        ui.add_space(8.0);
        if botao(ui, tokens, Peso::Comum, icones::ADICIONAR, "Nova fila").clicked() {
            *self = Self::nova();
        }
    }

    fn formulario(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        match self.atual.clone() {
            Some(nome) => self.ligar_ou_parar(ui, tokens, retrato, &nome, pedidos),
            None => {
                rotulo(ui, tokens, "Nome da fila");
                let nomes = ("Nome da fila", "Madrugada");
                entrada(ui, tokens, Id::unique("nome-da-fila"), nomes, &mut self.nome);
            }
        }
        ui.add_space(14.0);
        rotulo(ui, tokens, "Downloads ao mesmo tempo");
        let nomes = ("Downloads ao mesmo tempo", "1 a 8");
        entrada_de(ui, tokens, Id::unique("simultaneos"), nomes, &mut self.simultaneos, 72.0);
        ui.add_space(14.0);
        caixa(ui, tokens, &mut self.agendar, "Ligar e desligar por horário");
        if self.agendar {
            self.horarios(ui, tokens);
        }
    }

    /// Devolve se a pessoa fechou.
    fn rodape(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) -> bool {
        if let Some(resultado) = &self.resultado {
            dialogo::resultado(ui, tokens, resultado);
        }
        let remover = self
            .atual
            .as_ref()
            .filter(|nome| nome.as_str() != FILA_PRINCIPAL)
            .map(|_| if self.confirmando { "Confirmar remoção" } else { "Remover fila" });
        let pronto = self.esperando.is_none();
        match dialogo::rodape(ui, tokens, "Salvar fila", pronto, remover) {
            Acao::Salvar => {
                self.confirmando = false;
                match self.montar(&retrato.estado.filas) {
                    Ok(fila) => {
                        self.resultado = None;
                        self.esperando = Some(Acao::Salvar);
                        pedidos.push(Pedido::SalvarFila(fila));
                    }
                    Err(motivo) => self.resultado = Some(Err(motivo)),
                }
            }
            Acao::Remover if !self.confirmando => self.confirmando = true,
            Acao::Remover => {
                if let Some(nome) = &self.atual {
                    self.esperando = Some(Acao::Remover);
                    pedidos.push(Pedido::RemoverFila(nome.clone()));
                }
            }
            Acao::Fechar => return true,
            Acao::Nada => {}
        }
        false
    }

    /// Iniciar e parar valem na hora, sem salvar.
    fn ligar_ou_parar(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        retrato: &Retrato,
        nome: &str,
        pedidos: &mut Vec<Pedido>,
    ) {
        let Some(fila) = retrato.estado.filas.iter().find(|fila| fila.nome == nome) else { return };
        ui.label(eframe::egui::RichText::new(nome).font(tema::enfase()).color(tokens.texto));
        ui.add_space(4.0);
        let situacao = if fila.ligada {
            "Ligada: os downloads dela andam."
        } else {
            "Parada: os downloads dela esperam, com o progresso guardado."
        };
        nota(ui, tokens, situacao);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if fila.ligada {
                if botao(ui, tokens, Peso::Comum, icones::PAUSAR, "Parar fila").clicked() {
                    pedidos.push(Pedido::PararFila(nome.to_owned()));
                }
            } else if botao(ui, tokens, Peso::Comum, icones::RETOMAR, "Iniciar fila").clicked() {
                pedidos.push(Pedido::IniciarFila(nome.to_owned()));
            }
        });
    }

    fn horarios(&mut self, ui: &mut Ui, tokens: &Tokens) {
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let campos = [("Início", "03:00", &mut self.inicio), ("Parada", "06:00", &mut self.parada)];
            for (nome, dica, texto) in campos {
                ui.vertical(|ui| {
                    rotulo(ui, tokens, nome);
                    entrada_de(ui, tokens, Id::unique(nome), (nome, dica), texto, 88.0);
                });
            }
        });
        ui.add_space(8.0);
        if opcao(ui, tokens, !self.uma_vez, "Todo dia") {
            self.uma_vez = false;
        }
        if opcao(ui, tokens, self.uma_vez, "Só num dia") {
            self.uma_vez = true;
        }
        if self.uma_vez {
            ui.add_space(4.0);
            entrada_de(ui, tokens, Id::unique("dia"), ("Dia", "31/12/2026"), &mut self.dia, 120.0);
        }
        ui.add_space(4.0);
        nota(ui, tokens, "Sem parada, a agenda só liga. O relógio é o do computador.");
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn rascunho(inicio: &str, parada: &str) -> Filas {
        let (inicio, parada) = (inicio.to_owned(), parada.to_owned());
        Filas { nome: "Noite".to_owned(), agendar: true, inicio, parada, ..Filas::nova() }
    }

    #[test]
    fn formulario_vira_fila_ou_diz_o_que_corrigir() {
        let filas = puxa_motor::dominio::estado::Estado::default().filas;
        let fila = rascunho("03:00", "06:00").montar(&filas).unwrap();
        assert_eq!((fila.nome.as_str(), fila.simultaneos, fila.ligada), ("Noite", 3, true));
        assert_eq!(Filas::de(&fila).montar(&filas).unwrap(), fila, "abrir e salvar não muda nada");

        let recusas = [
            (rascunho("3h", ""), "Início"),
            (rascunho("03:00", "25:00"), "Parada"),
            (rascunho("03:00", "03:00"), "iguais"),
            (Filas { nome: " ".to_owned(), ..Filas::nova() }, "nome"),
            (Filas { nome: FILA_PRINCIPAL.to_owned(), ..Filas::nova() }, "Já existe"),
            (Filas { simultaneos: "9".to_owned(), ..rascunho("03:00", "") }, "1 a 8"),
            (Filas { uma_vez: true, dia: "31/02/2026".to_owned(), ..rascunho("03:00", "") }, "Dia"),
        ];
        for (rascunho, trecho) in recusas {
            let motivo = rascunho.montar(&filas).unwrap_err();
            assert!(motivo.contains(trecho), "{motivo}");
        }
    }
}
