//! Categorias: que extensões vão para qual pasta.

use std::path::Path;

use eframe::egui::{Id, Key, Modifiers, Ui};
use puxa_motor::Categoria;
use puxa_motor::dominio::estado::Ajustes;
use puxa_motor::dominio::nome::categoria;

use super::dialogo::{self, Acao, nota, rotulo};
use super::lista::nome_mostrado;
use crate::componentes::{Aba, Peso, aba, botao, entrada, entrada_de, icone_da_categoria};
use crate::ponte::{Pedido, Retrato};
use crate::tema::Tokens;
use crate::{formato, icones};

/// O rascunho da categoria aberta no formulário.
#[derive(Default)]
pub struct Categorias {
    /// Posição na lista. `None` é uma categoria nova.
    atual: Option<usize>,
    nome: String,
    extensoes: String,
    pub pasta: String,
    /// O pedido saiu e a resposta não chegou.
    esperando: Option<Acao>,
    resultado: Option<Result<String, String>>,
    /// Remover pede um segundo clique.
    confirmando: bool,
}

impl Categorias {
    pub fn de(categorias: &[Categoria], posicao: usize) -> Self {
        let Some(categoria) = categorias.get(posicao) else { return Self::default() };
        Self {
            atual: Some(posicao),
            nome: categoria.nome.clone(),
            extensoes: categoria.extensoes.join(" "),
            pasta: formato::caminho_curto(&categoria.pasta),
            ..Self::default()
        }
    }

    /// A lista inteira com o rascunho no lugar, ou o que falta corrigir.
    fn montar(&self, categorias: &[Categoria]) -> Result<Vec<Categoria>, String> {
        let nome = self.nome.trim();
        if nome.is_empty() {
            return Err("Dê um nome à categoria.".to_owned());
        }
        let repetido = categorias.iter().enumerate().any(|(posicao, c)| c.nome == nome && Some(posicao) != self.atual);
        if repetido {
            return Err(format!("Já existe uma categoria chamada {nome}."));
        }
        let extensoes: Vec<String> = self
            .extensoes
            .split([' ', ',', ';'])
            .map(|extensao| extensao.trim_start_matches(['*', '.']).to_lowercase())
            .filter(|extensao| !extensao.is_empty())
            .collect();
        if extensoes.is_empty() {
            return Err("Escreva pelo menos uma extensão, como gpx.".to_owned());
        }
        let pasta = match self.pasta.trim() {
            "" => Path::new(nome).to_owned(),
            texto => formato::caminho_inteiro(texto),
        };
        let nova = Categoria { nome: nome.to_owned(), extensoes, pasta };
        let mut lista = categorias.to_vec();
        match self.atual.and_then(|posicao| lista.get_mut(posicao)) {
            Some(atual) => *atual = nova,
            None => lista.push(nova),
        }
        Ok(lista)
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
        self.receber(resposta, &retrato.estado.categorias);
        let esc = ui.input_mut(|entrada| entrada.consume_key(Modifiers::NONE, Key::Escape));
        let (fechou, _) = dialogo::abrir(ui, tokens, "Categorias", 640.0, |ui| {
            dialogo::corpo(ui, |ui| {
                dialogo::em_duas_colunas(
                    ui,
                    tokens,
                    "Categorias",
                    self,
                    |ui, tela| tela.lista(ui, tokens, retrato),
                    |ui, tela| tela.formulario(ui, tokens, retrato, pedidos),
                );
            });
            self.rodape(ui, tokens, retrato, pedidos)
        });
        esc || fechou
    }

    fn receber(&mut self, resposta: Option<&Result<u64, String>>, categorias: &[Categoria]) {
        let (Some(acao), Some(resposta)) = (self.esperando, resposta) else { return };
        self.esperando = None;
        if let Err(motivo) = resposta {
            self.resultado = Some(Err(formato::frase(motivo)));
            return;
        }
        if acao == Acao::Remover {
            *self = Self::de(categorias, 0);
            self.resultado = Some(Ok("Categoria removida. Os arquivos continuam onde estão.".to_owned()));
            return;
        }
        let salva = categorias.iter().position(|categoria| categoria.nome == self.nome.trim());
        self.atual = salva.or(self.atual);
        self.resultado = Some(Ok("Categoria salva.".to_owned()));
    }

    fn lista(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato) {
        let categorias = &retrato.estado.categorias;
        if categorias.is_empty() {
            nota(ui, tokens, "Nenhuma categoria. Tudo vai para a pasta padrão.");
        }
        for (posicao, da_vez) in categorias.iter().enumerate() {
            let e_dela = |nome: String| categoria(&nome, categorias).is_some_and(|c| c.nome == da_vez.nome);
            let downloads = retrato.estado.downloads.iter();
            let dados = Aba {
                icone: icone_da_categoria(&da_vez.nome),
                cor: tokens.texto_2,
                texto: &da_vez.nome,
                quantos: downloads.filter(|download| e_dela(nome_mostrado(download))).count(),
                escolhida: self.atual == Some(posicao),
                so_icone: false,
            };
            if aba(ui, tokens, &dados).clicked() {
                *self = Self::de(categorias, posicao);
            }
        }
        ui.add_space(8.0);
        if botao(ui, tokens, Peso::Comum, icones::ADICIONAR, "Nova categoria").clicked() {
            *self = Self::default();
        }
    }

    fn formulario(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        rotulo(ui, tokens, "Nome");
        entrada(ui, tokens, Id::unique("nome-da-categoria"), ("Nome", "Mapas"), &mut self.nome);
        ui.add_space(14.0);
        rotulo(ui, tokens, "Extensões");
        entrada(ui, tokens, Id::unique("extensoes"), ("Extensões", "gpx kml"), &mut self.extensoes);
        ui.add_space(14.0);
        rotulo(ui, tokens, "Pasta");
        ui.horizontal(|ui| {
            let largura = ui.available_width() - 102.0;
            let nomes = ("Pasta", "Vazio usa o nome da categoria");
            entrada_de(ui, tokens, Id::unique("pasta-da-categoria"), nomes, &mut self.pasta, largura);
            if botao(ui, tokens, Peso::Comum, icones::PASTA, "Escolher").clicked() {
                pedidos.push(Pedido::EscolherPasta);
            }
        });
        ui.add_space(6.0);
        nota(ui, tokens, &explicacao(&retrato.estado.ajustes));
    }

    /// Devolve se a pessoa fechou.
    fn rodape(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) -> bool {
        if let Some(resultado) = &self.resultado {
            dialogo::resultado(ui, tokens, resultado);
        }
        let remover = self.atual.map(|_| if self.confirmando { "Confirmar remoção" } else { "Remover categoria" });
        let pronto = self.esperando.is_none();
        match dialogo::rodape(ui, tokens, "Salvar categoria", pronto, remover) {
            Acao::Salvar => {
                self.confirmando = false;
                match self.montar(&retrato.estado.categorias) {
                    Ok(lista) => {
                        self.resultado = None;
                        self.esperando = Some(Acao::Salvar);
                        pedidos.push(Pedido::MudarCategorias(lista));
                    }
                    Err(motivo) => self.resultado = Some(Err(motivo)),
                }
            }
            Acao::Remover if !self.confirmando => self.confirmando = true,
            Acao::Remover => {
                let mut lista = retrato.estado.categorias.clone();
                if let Some(posicao) = self.atual.filter(|posicao| *posicao < lista.len()) {
                    lista.remove(posicao);
                    self.esperando = Some(Acao::Remover);
                    pedidos.push(Pedido::MudarCategorias(lista));
                }
            }
            Acao::Fechar => return true,
            Acao::Nada => {}
        }
        false
    }
}

fn explicacao(ajustes: &Ajustes) -> String {
    let padrao = ajustes.pasta_padrao.as_deref().map(formato::caminho_curto);
    let padrao = padrao.as_deref().unwrap_or("Downloads");
    format!("Vale para quem entra sem pasta escolhida. Um nome sem caminho fica dentro de {padrao}.")
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn categoria_nova_entra_no_fim_e_a_editada_fica_no_lugar() {
        let prontas = Categoria::padrao();
        let [nome, extensoes] = ["Mapas", ".GPX, *.kml"].map(str::to_owned);
        let nova = Categorias { nome, extensoes, ..Categorias::default() };
        let lista = nova.montar(&prontas).unwrap();
        assert_eq!(lista.len(), prontas.len() + 1);
        let mapas = &lista[prontas.len()];
        assert_eq!((mapas.extensoes.join(" "), mapas.pasta.as_path()), ("gpx kml".to_owned(), Path::new("Mapas")));

        let editada = Categorias { pasta: "Arquivados".to_owned(), ..Categorias::de(&prontas, 1) };
        let lista = editada.montar(&prontas).unwrap();
        assert_eq!((lista.len(), lista[1].pasta.as_path()), (prontas.len(), Path::new("Arquivados")));

        let repetida = Categorias { nome: "Música".to_owned(), ..Categorias::de(&prontas, 0) };
        assert!(repetida.montar(&prontas).unwrap_err().contains("Já existe"));
        let sem_extensao = Categorias { extensoes: " . ".to_owned(), ..Categorias::de(&prontas, 0) };
        assert!(sem_extensao.montar(&prontas).unwrap_err().contains("extensão"));
    }
}
