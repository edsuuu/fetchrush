# Puxa: validação

QA de 23/12/2026 sobre o commit `bd47cc4`, em macOS ARM64 com Rust 1.97.1, Node 24 e o Chrome instalado. Tudo em `127.0.0.1`, com arquivos gerados na hora.

**Resultado dos 40 critérios:** 39 passou, 0 falhou, 1 não testado (o 30, que depende do CI no GitHub). Dentro dos que passaram, a parte do Windows do critério 7 também não foi testada.

Falta a revisão por alguém que não escreveu o código.

## Seguindo o README

Clone novo numa pasta temporária, sem `target/`. A única diferença do texto: `PUXA_DIR` apontando para o temporário, para não tocar na lista de quem roda.

| Passo | Resultado |
|---|---|
| `git clone https://github.com/edsuuu/puxa` | não testado: o repositório não foi publicado. Foi usado um clone local |
| `cargo build --release` | `Finished ... in 10m 59s`, com `CARGO_BUILD_JOBS=2` e o Mac dividido com outros times |
| `cargo run --release -p puxa-falhas -- --tamanho 64 --taxa 1024` | mostrou o endereço e o SHA-256 `fad3a28c...c8f3` |
| `cargo run --release -p puxa-cli -- baixar ... -o baixados`, com Ctrl-C | parou em 40%, `erro: pausado; rode o mesmo comando para continuar`, código 130, só `exemplo.bin.puxa` na pasta |
| o mesmo comando de novo | continuou de 43% até 100%, código 0 |
| `shasum -a 256 baixados/exemplo.bin` | `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3`, igual ao do servidor |
| `cargo run --release -p puxa-app` e, noutro terminal, `baixar` | janela aberta, API em `127.0.0.1:4260`; `baixar` saiu com código 3 |
| `adicionar` e `lista` com a janela aberta | `adicionar` entrou; `lista` mostrou `baixando 28%` e depois `concluído 100%`; SHA igual |
| Tabela "Linha de comando" (`baixar --conexoes --limite`, `adicionar --fila`, `lista --json`, `remover`, `servir --porta --ate-concluir`, `--sem-api`) | todos fizeram o descrito |
| Colar o endereço em **Adicionar**, na janela | coberto só pelos testes de tela; não foi clicado à mão |
| Instalação no Windows e no Linux | não testado |

## Critérios

Os nomes e a marca `ok` vêm da saída dos comandos.

| Nº | O que é | Marca | Comando | Saída |
|---|---|---|---|---|
| 1 | 64 MiB em 8 trechos, SHA igual | **passou** | `cargo test --workspace` | `criterio_01_arquivo_de_64_mib_em_8_trechos ... ok` |
| 2 | servidor corta toda resposta | **passou** | `cargo test --workspace` | `criterio_02_servidor_que_corta_toda_resposta ... ok` |
| 3 | servidor ignora `Range`; lista mostra "não retoma" | **passou** | `cargo test --workspace` | `criterio_03_servidor_que_ignora_range ... ok`; `criterio_03_a_pessoa_fica_sabendo_que_nao_retoma ... ok` |
| 4 | arquivo muda, `If-Range` honrado | **passou** | `cargo test --workspace` | `criterio_04_arquivo_que_muda_com_if_range_honrado ... ok` |
| 5 | arquivo muda, `If-Range` ignorado | **passou** | `cargo test --workspace` | `criterio_05_arquivo_que_muda_com_if_range_ignorado ... ok` |
| 6 | servidor mente o tamanho (a, b, c) | **passou** | `cargo test --workspace` | `criterio_06a_servidor_que_anuncia_mais_do_que_tem ... ok`; `criterio_06b_content_range_com_inicio_errado_nao_escreve_nada ... ok`; `criterio_06b_content_range_com_total_errado_nunca_conclui_com_conteudo_errado ... ok`; `criterio_06c_excedente_do_trecho_e_descartado ... ok` |
| 7 | SIGKILL 20 vezes. A parte do Windows (`TerminateProcess`) não rodou: só no CI | **passou** | `cargo test -p puxa-cli --test matar -- --include-ignored criterio_07` | `criterio_07_morto_20_vezes_em_momentos_sorteados ... ok`; `2 passed; 0 failed` em 56 s |
| 8 | sem validador forte | **passou** | `cargo test --workspace` | `criterio_08_sem_validador_forte_usa_uma_conexao_e_recomeca_do_zero ... ok` |
| 9 | só existe `.puxa` até o fim | **passou** | `cargo test --workspace` | `criterio_09_so_existe_o_parcial_ate_o_fim ... ok` |
| 10 | nome ocupado vira `nome (1).ext` | **passou** | `cargo test --workspace` e `puxa baixar` duas vezes na mesma pasta | `criterio_10_nome_ocupado_vira_nome_1 ... ok`; `criterio_10_nome_ocupado_no_meio_do_download_nao_e_sobrescrito ... ok`; na pasta: `exemplo (1).bin` e `exemplo.bin` |
| 11 | 8 conexões em até 1/4 do tempo de 1 | **passou** | `cargo test --workspace` | `criterio_11_oito_conexoes_sao_4_vezes_mais_rapidas_que_uma ... ok`. A medida publicada (4,31 s e 32,48 s) é a de `docs/evidencias/medicoes.json`; `bin/medir.sh` não foi repetido nesta validação |
| 12 | divisão dinâmica | **passou** | `cargo test --workspace` | `criterio_12_conexao_livre_assume_a_metade_final_do_trecho_atrasado ... ok` |
| 13 | limite global, mudado durante o download | **passou** | `cargo test --workspace` | `criterio_13_limite_global_vale_para_a_soma_e_muda_na_hora ... ok` |
| 14 | teto de conexões e 429/503 | **passou** | `cargo test --workspace` | `criterio_14_o_servidor_nunca_ve_conexoes_a_mais ... ok`; `criterio_14_servidor_que_recusa_conexao_extra_segue_com_as_que_funcionam ... ok` |
| 15 | fila com 2 simultâneos; iniciar e parar | **passou** | `cargo test --workspace` | `criterio_15_a_fila_nunca_passa_de_2_ativos_e_parar_nao_perde_progresso ... ok`; `fila_de_dois_nunca_passa_de_dois_e_para_e_volta_pelo_teclado ... ok` |
| 16 | agenda | **passou** | `cargo test --workspace` | `criterio_16_a_agenda_liga_e_desliga_a_fila_no_horario ... ok`; `horario_salvo_pela_tela_liga_a_fila_parada ... ok` |
| 17 | categorias e nomes maliciosos | **passou** | `cargo test --workspace` | `criterio_17_cada_categoria_tem_a_sua_pasta ... ok`; `criterio_17_nome_do_servidor_fica_na_pasta_e_a_categoria_escolhe_a_subpasta ... ok`; `zip_vai_para_compactados_categoria_nova_funciona_e_nome_malicioso_fica_dentro ... ok` |
| 18 | fechar e abrir mantém tudo | **passou** | `cargo test --workspace` | `criterio_18_fechar_e_abrir_mantem_tudo ... ok` |
| 19 | lote de 20 com linha inválida | **passou** | `cargo test --workspace` | `vinte_linhas_coladas_viram_vinte_downloads_e_a_linha_invalida_segura_o_lote ... ok` |
| 20 | colunas da lista e ordenação por qualquer uma | **passou** | `cargo test --workspace` e um teste temporário que clica as 7 colunas (o do repositório só clica "Nome") | `a_linha_diz_estado_progresso_velocidade_tempo_e_motivo ... ok`; `clique_na_coluna_ordena_e_o_filtro_nao_deixa_selecao_escondida ... ok`; as 7 colunas mudaram a ordem nos dois cliques, "Fila" com três filas diferentes |
| 21 | tudo por teclado, foco visível, controles com nome | **passou** | `cargo test --workspace`, imagem do foco após dois Tabs e teste temporário de "Abrir pasta" com um `open` falso no `PATH` | `todas_as_acoes_saem_so_com_tab_e_espaco ... ok`; `nenhum_controle_sem_nome_em_nenhum_estado ... ok`; contorno laranja no botão focado; chamada registrada: `open -R <pasta>/exemplo.iso`. O Finder não foi aberto e o VoiceOver não foi usado |
| 22 | telas, larguras, temas, 5.000 itens, quadro e contraste | **passou** | `cargo test --workspace` e `cargo test -p puxa-app --release --test quadro -- --ignored` | `cinco_mil_itens_desenham_so_as_linhas_a_vista ... ok`; `mediana_de_um_quadro_com_cinco_mil_itens ... ok`; mediana 0,43 ms e p95 4,32 ms em `docs/evidencias/quadro.json`; imagens em `docs/evidencias/design/app-*.png` |
| 23 | painel de detalhe | **passou** | `sh bin/print-janela.sh` | `site/midia/janela-escuro.png`: 8 trechos, velocidade de cada um, "retoma de onde parou", endereço e pasta |
| 24 | CLI com o mesmo motor, erro em uma linha, Ctrl-C | **passou** | `cargo test --workspace` e os comandos do README | `criterio_24_adicionar_remover_servir_e_lista ... ok`; `criterio_24_ctrl_c_pausa_limpo_e_rodar_de_novo_retoma ... ok`; `criterio_24_argumento_errado_sai_em_uma_linha ... ok` |
| 25 | API local | **passou** | `cargo test --workspace` | `criterio_25_so_entra_quem_tem_o_token_o_host_certo_e_nao_e_um_site ... ok`; `criterio_25_corpo_grande_demais_url_torta_e_pedido_torto_nao_criam_download ... ok`; `escuta_so_no_127_0_0_1_e_o_token_fica_num_arquivo_so_do_dono ... ok` |
| 26 | extensão. O uso no navegador do dono depende dele | **passou** | `node --test extensao/testes/simulado.test.mjs` e `node extensao/testes/navegador.mjs` | `pass 9, fail 0`; no Chrome sem janela: `ok - o navegador cancelou o download dele`, `ok - o Puxa recebeu o download e o arquivo tem o SHA-256 da origem`, `ok - com a API fora do ar o navegador concluiu`, `ok - nenhum processo do perfil de teste ficou` |
| 27 | HTTPS com `--ca` | **passou** | `cargo test --workspace` | `criterio_27_https_com_autoridade_de_teste ... ok`; `criterio_27_certificado_desconhecido_e_recusado_sem_insistir ... ok` |
| 28 | endereços e redirecionamentos recusados | **passou** | `cargo test --workspace` | `criterio_28_redirecionamento_de_https_para_http_e_recusado ... ok`; `criterio_28_dez_redirecionamentos_passam_e_onze_nao ... ok`; `criterio_28_redirecionamento_para_senha_ou_outro_esquema_nao_chega_ao_diario ... ok` |
| 29 | página no lugar do arquivo (a, b) | **passou** | `cargo test --workspace` | `criterio_29a_tamanho_diferente_do_visto_pelo_navegador_termina_em_erro_sem_arquivo ... ok`; `criterio_29b_pagina_no_lugar_do_arquivo ... ok`; `criterio_29b_pagina_de_login_pelo_menu_de_contexto_termina_em_erro_sem_arquivo ... ok` |
| 30 | suíte no macOS, check no Windows e CI nos três sistemas | **não testado** | `cargo test --workspace` e `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` | No macOS ARM64: 251 passaram, 0 falharam, 3 ignorados (rodados à parte); o check do Windows saiu com código 0. O CI e os artefatos `.exe` não rodaram: dependem da publicação |
| 31 | seguir o README do zero | **passou** | seção "Seguindo o README", abaixo | SHA igual. Quem seguiu foi o agente de QA, não uma pessoa; o `git clone` do GitHub virou um clone local |
| 32 | página sem build, produto na primeira dobra, 375, 768 e 1440 px | **passou** | `node qa/capturar.mjs` e leitura das imagens | `ok` nas 6 combinações de largura e tema, 12 mídias carregadas; `docs/evidencias/design/site-*.png`. Só no Chrome |
| 33 | licença, NOTICE, arquivos da comunidade | **passou** | `test -s` em cada arquivo | `LICENSE` (Apache 2.0), `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, dois modelos de issue, modelo de PR e `docs/primeiras-tarefas.md` (7 tarefas) |
| 34 | tamanhos de borda e sem tamanho (a a d) | **passou** | `cargo test --workspace` | `criterio_34a_tamanhos_de_borda ... ok`; `criterio_34b_chunked_inteiro_conclui_sem_total ... ok`; `criterio_34c_chunked_cortado_nunca_conclui_com_o_pedaco ... ok`; `criterio_34d_corpo_que_acaba_no_fechamento_conclui_com_aviso ... ok` |
| 35 | redirecionador com dois espelhos | **passou** | `cargo test --workspace` | `criterio_35_trechos_ficam_no_espelho_da_sonda_ate_depois_da_retomada ... ok`; `criterio_35_depois_da_morte_pede_direto_ao_espelho_guardado ... ok` |
| 36 | servidor sem saída termina em erro | **passou** | `cargo test --workspace` | `criterio_36_servidor_que_corta_e_nao_retoma_termina_em_erro ... ok`; `criterio_36_servidor_que_mente_o_tamanho_sem_range_termina_em_erro ... ok` |
| 37 | conexão muda | **passou** | `cargo test --workspace` | `criterio_37_conexao_muda_e_abandonada ... ok`; `criterio_37_esperar_pelo_limite_nao_conta_como_silencio ... ok` |
| 38 | morte durante a finalização | **passou** | `cargo test --workspace` | `criterio_38_morte_na_finalizacao_volta_como_concluido ... ok`; `criterio_38_o_que_morreu_ao_finalizar_abre_concluido_sem_usar_a_rede ... ok` |
| 39 | pasta de dados ocupada | **passou** | `cargo test --workspace` e `puxa baixar` com a janela aberta | `criterio_39_com_a_trava_ocupada_todo_comando_sai_com_codigo_3 ... ok`; `criterio_39_sem_api_do_outro_lado_adicionar_e_lista_saem_com_codigo_3 ... ok`; `criterio_39_a_segunda_instancia_nao_abre_nem_escreve ... ok` |
| 40 | `Content-Encoding` não pedido | **passou** | `cargo test --workspace` | `criterio_40_compressao_que_ninguem_pediu ... ok` |

## Outras conferências

| Comando | Saída |
|---|---|
| `cargo test --workspace --locked` | código 0; 251 passaram, 0 falharam, 3 ignorados |
| `cargo test -p puxa-motor --test caos --test propriedades -- --include-ignored` | `trinta_sementes_terminam_em_arquivo_inteiro_ou_erro_limpo ... ok` e 8 propriedades ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | código 0 |
| `cargo fmt --check` | código 0 |
| `ruby -ryaml` nos dois workflows | carregaram |

## Mídias

Todas em `site/midia/`, carregadas pela página. Nenhuma tela foi montada: saíram do produto rodando contra o `puxa-falhas`, com nomes de conteúdo livre.

| Arquivo | Como saiu |
|---|---|
| `janela-escuro.png`, `janela-claro.png` | janela real, gravada por ela mesma (`puxa-app --print`, pelo roteiro de `bin/print-janela.sh`; no claro, o tema é trocado nos ajustes antes de abrir) |
| `puxa.mp4`, `puxa-capa.png` | `KITTEST_RECORD=1 cargo test -p puxa-app --features video --test roteiro`: interface e motor reais, renderizada fora da tela, o que a legenda do vídeo diz. 35,5 s, 4 quadros por segundo, H.264 |
| `tela-*-escuro.png`, `tela-*-claro.png` | interface e motor reais, renderizadas fora da tela por um teste temporário que não foi para o repositório |

Gravar a tela do Mac é negado neste computador: não há vídeo da janela real.

## Para o dev

Nenhum critério falhou. O que apareceu fora deles, sem correção aqui:

1. **Ajuda da linha de comando meio em inglês.** Passos: `puxa --help` ou `puxa baixar --help`. Esperado: tudo em português. Obtido: `Usage:`, `Commands:`, `Arguments:`, `Options:`, `Print help`, `Print version`, `[default: Principal]`.
2. **`remover` com o Puxa aberto manda usar `adicionar`.** Passos: abrir a janela e rodar `puxa remover 1`. Esperado: uma linha que diga o que fazer para remover (remover na janela, ou fechá-la). Obtido: `use \`puxa adicionar <URL>\` ou feche a outra instância`, código 3.
3. **No tema claro, o que falta baixar fica quase preto.** Passos: escolher o tema claro e olhar um download em 14% (`site/midia/janela-claro.png`). Esperado: a parte vazia parecer vazia. Obtido: o bloco escuro (`--trilho` `#141414`) chama mais que o laranja. Vale também para a página. O contraste passa.
4. **Pasta padrão diferente entre comandos.** Passos: `puxa adicionar URL` sem `-o`, com o `servir` aberto. O arquivo vai para a pasta de downloads do sistema, enquanto `baixar` sem `-o` grava na pasta atual. O `--help` diz; o README não.
5. **`cargo run -p` compila de novo depois do `cargo build --release`.** Passos: os do README. Obtido: mais 34 s e 48 s de compilação nas duas primeiras chamadas.
6. **Ordenação testada em uma coluna só.** O teste do repositório clica apenas "Nome"; as sete foram conferidas aqui por um teste temporário.
7. **Dois commits do histórico têm `Co-Authored-By`** (`88b32a8` e `e2d0175`), contra a regra do time. O histórico não foi reescrito.

## Caminhos, nomes, processos e temporários

| Conferência | Resultado |
|---|---|
| Caminho absoluto de usuário e nome do dono nos arquivos (texto e binário), nos diffs, nas mensagens e nos binários do histórico | nada encontrado |
| Autores e committers | só `edsuuu`, com o e-mail `noreply` do GitHub |
| `lsof` nas portas 4260 a 4269 e `ps` | nenhum processo do Puxa aberto no fim |
| `programa/bin/faxina` | `0 sobra(s)` |
| `/private/tmp/puxa-*` | o temporário desta validação foi apagado. `puxa-39gxgqys`, `puxa-9CMCWs` e `puxa-aSr6da` já existiam, de tarefas anteriores, e ficaram |
| Pasta de downloads do dono | um ensaio meu do item 4 gravou `exemplo.bin` (2 MiB gerados) lá. Conferido pelo SHA-256, movido para o temporário e apagado com ele |

## Depende do dono

1. Publicar em `edsuuu/puxa`, ligar o Pages e o "Report a vulnerability", e rodar o CI.
2. Carregar a extensão no navegador dele.
3. VoiceOver e NVDA, e abrir a janela no Windows e no Linux.
4. Baixar de um site real.
5. Assinar e notarizar os binários.
