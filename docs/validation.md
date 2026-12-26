# Fetchrush: validação

Rodada de 24/12/2026, depois da troca de nome e do código em inglês, em macOS ARM64 (27.2) com Rust 1.97.1 e Node 24. Tudo em `127.0.0.1`, com arquivos gerados na hora. Quem rodou foi o dev que fez a mudança. O que vem da rodada anterior, feita por um QA sobre o commit `c77fcd0`, e não foi repetido está escrito como tal.

**Resultado dos 40 critérios:** 39 passou, 0 falhou, 1 não testado (o 30, que depende do CI no GitHub). A parte do Windows do critério 7 também não foi testada.

**Falta uma regra do programa:** o teste da janela com o `appassert` (seção "Regras do programa").

Falta a revisão por alguém que não escreveu o código.

## Seguindo o README

Binários de `cargo build --release`, no próprio repositório, com `FETCHRUSH_DIR` apontando para uma pasta temporária, para não tocar na lista de quem roda.

| Passo | Resultado |
|---|---|
| `git clone https://github.com/edsuuu/fetchrush` | não testado: o repositório não foi publicado |
| `fetchrush-faults --size 64 --rate 1024` | mostrou o endereço em `127.0.0.1:4759` e o SHA-256 `fad3a28c...c8f3` |
| `fetchrush download ... -o downloads`, com Ctrl-C aos 3 s | `erro: pausado; rode o mesmo comando para continuar`, código 130, só `example.bin.fetchrush` na pasta, `pausado 37%` na lista |
| o mesmo comando de novo | continuou e terminou, código 0 |
| `shasum -a 256 downloads/example.bin` | `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3`, igual ao do servidor |
| `remove 1` | código 0 |
| `serve --port 4751` e, noutro processo, `add` e `list` | `baixando 37%` |
| O servidor cai no meio | na primeira consulta depois da queda, e nas sete seguintes, uma por segundo: `conectando 37%`. Antes eram cerca de 70 s de `baixando` |
| O servidor volta 8 s depois | `concluído 100%`, SHA igual. `serve` encerrado com Ctrl-C, código 0 |
| Janela aberta e, noutro terminal, `download` e `add` | da rodada anterior: `download` saiu com código 3 e o `add` entrou |
| Queda de mais de 2 min | da rodada anterior: o download foi para `na fila`, com o motivo, e concluiu quando o servidor voltou |
| Colar o endereço em **Adicionar**, na janela | coberto só pelos testes de tela; não foi clicado à mão. A tela do Mac estava bloqueada |
| Instalação no Windows e no Linux | não testado |

## Critérios

Os nomes e a marca `ok` vêm da saída dos comandos.

| Nº | O que é | Marca | Comando | Saída |
|---|---|---|---|---|
| 1 | 64 MiB em 8 trechos, SHA igual | **passou** | `cargo test --workspace` | `criterion_01_64_mib_file_in_8_segments ... ok` |
| 2 | servidor corta toda resposta | **passou** | `cargo test --workspace` | `criterion_02_server_that_cuts_every_response ... ok` |
| 3 | servidor ignora `Range`; lista mostra "não retoma" | **passou** | `cargo test --workspace` | `criterion_03_server_that_ignores_range ... ok`; `criterion_03_the_person_is_told_it_does_not_resume ... ok` |
| 4 | arquivo muda, `If-Range` honrado | **passou** | `cargo test --workspace` | `criterion_04_file_that_changes_with_if_range_honored ... ok` |
| 5 | arquivo muda, `If-Range` ignorado | **passou** | `cargo test --workspace` | `criterion_05_file_that_changes_with_if_range_ignored ... ok` |
| 6 | servidor mente o tamanho (a, b, c) | **passou** | `cargo test --workspace` | `criterion_06a_server_that_announces_more_than_it_has ... ok`; `criterion_06b_content_range_with_wrong_start_writes_nothing ... ok`; `criterion_06b_content_range_with_wrong_total_never_completes_with_wrong_content ... ok`; `criterion_06c_segment_excess_is_discarded ... ok` |
| 7 | SIGKILL 20 vezes. A parte do Windows (`TerminateProcess`) não rodou: só no CI | **passou** | `cargo test -p fetchrush-cli --test kill -- --include-ignored` | `criterion_07_killed_20_times_at_random_moments ... ok`; `9 passed; 0 failed` em 56,49 s |
| 8 | sem validador forte | **passou** | `cargo test --workspace` | `criterion_08_without_a_strong_validator_uses_one_connection_and_restarts_from_zero ... ok` |
| 9 | só existe `.fetchrush` até o fim | **passou** | `cargo test --workspace` | `criterion_09_only_the_partial_exists_until_the_end ... ok` |
| 10 | nome ocupado vira `nome (1).ext` | **passou** | `cargo test --workspace` e `fetchrush download` duas vezes na mesma pasta | `criterion_10_taken_name_becomes_name_1 ... ok`; `criterion_10_name_taken_during_the_download_is_not_overwritten ... ok`; na pasta: `example (1).bin` e `example.bin` |
| 11 | 8 conexões em até 1/4 do tempo de 1 | **passou** | `cargo test --workspace` | `criterion_11_eight_connections_are_4_times_faster_than_one ... ok`. `cargo xtask measure`, em release: 4,30 s com 8 conexões e 32,51 s com 1, 7,57 vezes. É a medida publicada |
| 12 | divisão dinâmica | **passou** | `cargo test --workspace` | `criterion_12_free_connection_takes_the_last_half_of_the_late_segment ... ok` |
| 13 | limite global, mudado durante o download | **passou** | `cargo test --workspace` | `criterion_13_global_limit_applies_to_the_sum_and_changes_at_once ... ok` |
| 14 | teto de conexões e 429/503 | **passou** | `cargo test --workspace` | `criterion_14_the_server_never_sees_extra_connections ... ok`; `criterion_14_server_refusing_extra_connections_goes_on_with_the_working_ones ... ok` |
| 15 | fila com 2 simultâneos; iniciar e parar | **passou** | `cargo test --workspace` | `criterion_15_the_queue_never_exceeds_2_active_and_stopping_keeps_progress ... ok`; `queue_of_two_never_exceeds_two_and_stops_and_resumes_by_keyboard ... ok` |
| 16 | agenda | **passou** | `cargo test --workspace` | `criterion_16_the_schedule_starts_and_stops_the_queue_on_time ... ok`; `time_saved_on_the_screen_starts_the_stopped_queue ... ok` |
| 17 | categorias e nomes maliciosos | **passou** | `cargo test --workspace` | `criterion_17_each_category_has_its_folder ... ok`; `criterion_17_server_name_stays_in_the_folder_and_the_category_picks_the_subfolder ... ok`; `zip_goes_to_archives_new_category_works_and_malicious_name_stays_inside ... ok` |
| 18 | fechar e abrir mantém tudo | **passou** | `cargo test --workspace` | `criterion_18_closing_and_opening_keeps_all ... ok` |
| 19 | lote de 20 com linha inválida | **passou** | `cargo test --workspace` | `twenty_pasted_lines_become_twenty_downloads_and_an_invalid_line_holds_the_batch ... ok` |
| 20 | colunas da lista e ordenação por qualquer uma | **passou** | `cargo test --workspace` e um teste temporário que clica as 7 colunas (o do repositório só clica "Nome") | `row_tells_status_progress_speed_time_and_reason ... ok`; `column_click_sorts_and_the_filter_leaves_no_hidden_selection ... ok`; `qa_sete_colunas ... ok`: as 7 colunas mudaram a ordem nos dois cliques, "Fila" com três valores diferentes |
| 21 | tudo por teclado, foco visível, controles com nome | **passou** | `cargo test --workspace` | `every_action_works_with_tab_and_space_only ... ok`; `no_unnamed_control_in_any_status ... ok`; "Abrir pasta" chamou `open -R <folder>/example.iso` num teste temporário de 23/12, não repetido (o código dela não mudou). O Finder não foi aberto e o VoiceOver não foi usado |
| 22 | telas, larguras, temas, 5.000 itens, quadro e contraste | **passou** | `cargo test --workspace` e `cargo test -p fetchrush-app --release --test frame -- --ignored` | `five_thousand_items_draw_only_the_visible_rows ... ok`; `median_frame_with_five_thousand_items ... ok`; mediana 0,81 ms e p95 9,26 ms em 240 quadros, com o Mac dividido com outros projetos. Mede eventos, tela e malha na CPU: o desenho na placa de vídeo não entra; imagens em `docs/evidence/design/app-*.png` |
| 23 | painel de detalhe | **passou** | `cargo xtask capture` | imagens novas da janela real, com o Mac bloqueado, em `site/media/window-*.png`: 8 trechos, velocidade de cada um, "retoma de onde parou", endereço e pasta |
| 24 | CLI com o mesmo motor, erro em uma linha, Ctrl-C | **passou** | `cargo test --workspace` e os comandos do README | `criterion_24_add_remove_serve_and_list ... ok`; `criterion_24_ctrl_c_pauses_cleanly_and_running_again_resumes ... ok`; `criterion_24_wrong_argument_prints_one_line ... ok` |
| 25 | API local | **passou** | `cargo test --workspace` | `criterion_25_only_the_token_holder_with_the_right_host_and_no_site_gets_in ... ok`; `criterion_25_oversized_body_bad_url_and_bad_request_create_no_download ... ok`; `listens_only_on_127_0_0_1_and_the_token_file_belongs_to_the_owner ... ok` |
| 26 | extensão. O uso no navegador do dono depende dele | **passou** | `npx playwright test --project extension-api --project extension` | @QA26@ |
| 27 | HTTPS com `--ca` | **passou** | `cargo test --workspace` | `criterion_27_https_with_a_test_authority ... ok`; `criterion_27_unknown_certificate_is_refused_without_retrying ... ok` |
| 28 | endereços e redirecionamentos recusados | **passou** | `cargo test --workspace` | `criterion_28_redirect_from_https_to_http_is_refused ... ok`; `criterion_28_ten_redirects_pass_and_eleven_do_not ... ok`; `criterion_28_redirect_to_password_or_other_scheme_never_reaches_the_journal ... ok` |
| 29 | página no lugar do arquivo (a, b) | **passou** | `cargo test --workspace` | `criterion_29a_size_different_from_the_browser_ends_in_error_without_file ... ok`; `criterion_29b_page_instead_of_the_file ... ok`; `criterion_29b_login_page_from_the_context_menu_ends_in_error_without_file ... ok` |
| 30 | suíte no macOS, check no Windows e CI nos três sistemas | **não testado** | `cargo test --workspace` e `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` | No macOS ARM64: @TOTAL@. O check do Windows saiu com código 0. O CI e os artefatos `.exe` não rodaram: dependem da publicação |
| 31 | seguir o README do zero | **passou** | seção "Seguindo o README", acima | SHA igual. Quem seguiu foi o agente de QA, não uma pessoa; o `git clone` do GitHub virou um clone local |
| 32 | página sem build, produto na primeira dobra, 375, 768 e 1440 px | **passou** | `npx playwright test` e leitura das imagens | @QA32@ |
| 33 | licença, NOTICE, arquivos da comunidade | **passou** | `test -s` em cada arquivo | `LICENSE` (Apache 2.0), `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, dois modelos de issue, modelo de PR e `docs/first-tasks.md` (7 tarefas) |
| 34 | tamanhos de borda e sem tamanho (a a d) | **passou** | `cargo test --workspace` | `criterion_34a_edge_sizes ... ok`; `criterion_34b_whole_chunked_completes_without_total ... ok`; `criterion_34c_cut_chunked_never_completes_with_the_piece ... ok`; `criterion_34d_body_that_ends_by_closing_completes_with_a_warning ... ok` |
| 35 | redirecionador com dois espelhos | **passou** | `cargo test --workspace` | `criterion_35_segments_stay_on_the_probed_mirror_even_after_resuming ... ok`; `criterion_35_after_a_kill_asks_the_saved_mirror_directly ... ok` |
| 36 | servidor sem saída termina em erro | **passou** | `cargo test --workspace` | `criterion_36_server_that_cuts_and_does_not_resume_ends_in_error ... ok`; `criterion_36_server_that_lies_about_the_size_without_range_ends_in_error ... ok` |
| 37 | conexão muda | **passou** | `cargo test --workspace` | `criterion_37_mute_connection_is_abandoned ... ok`; `criterion_37_waiting_for_the_limit_does_not_count_as_silence ... ok` |
| 38 | morte durante a finalização | **passou** | `cargo test --workspace` | `criterion_38_kill_while_finishing_comes_back_completed ... ok`; `criterion_38_what_died_while_finishing_opens_completed_without_the_network ... ok` |
| 39 | pasta de dados ocupada | **passou** | `cargo test --workspace` e `fetchrush download` com a janela aberta | `criterion_39_with_the_lock_taken_every_command_exits_with_code_3 ... ok`; `criterion_39_without_an_api_on_the_other_side_add_and_list_exit_with_code_3 ... ok`; `criterion_39_the_second_instance_neither_opens_nor_writes ... ok` |
| 40 | `Content-Encoding` não pedido | **passou** | `cargo test --workspace` | `criterion_40_compression_nobody_asked_for ... ok` |

## Regras do programa

Valem mais que o plano e não estão nos 40 critérios.

| Regra | Marca | O que foi visto |
|---|---|---|
| Página no Playwright em Chromium, Firefox e WebKit, a 320, 375, 768, 1024, 1440 e 1920 px, nos dois temas, com e sem movimento reduzido, no repositório | **passou** | `npx playwright test`, em `qa/`: @QA32@ |
| A mesma suíte no CI | **não testado** | está no `ci.yml`, no trabalho `page`; nunca rodou no GitHub |
| Janela testada com o `appassert`, em vários tamanhos e nos dois temas | **não testado** | não há teste no repositório. O `appassert` pede a tela desbloqueada, e ela estava bloqueada. As telas são cobertas pelo `egui_kittest`, em 760, 1100 e 1440 px, nos dois temas, e a janela real pelas imagens do `--print` |
| Código em inglês | **passou** | ver "Nomes em inglês" |
| Uma linguagem por projeto | **passou** | Rust; TypeScript só nos testes do Playwright; HTML, CSS e JavaScript só no que o navegador roda (`site/` e `extension/`). `git ls-files` não lista `.py`, `.sh`, `.swift` nem `.mjs` |

### Nomes em inglês

Rodado em 25/12/2026, na raiz do repositório. Lê os arquivos de código versionados, tira comentários e textos entre aspas (e o texto corrido do HTML, os `name:` dos workflows e as expressões regulares dos testes, que citam mensagens) e mostra cada identificador com acento ou com um radical do código antigo. A última linha faz o mesmo com o nome de todos os arquivos.

```sh
PT='baix|fila|trecho|pasta|arquiv|lista|estado|diario|tamanho|veloc|conex|servid|limite([^d]|$)|agenda|categoria|ajuste|tela|janela|botao|linha|coluna|pausa|retom|puxa'
git ls-files '*.rs' '*.ts' '*.js' '*.toml' '*.yml' '*.html' '*.css' | PT="$PT" xargs perl -CSD -0777 -ne '
  $one = $ARGV =~ /\.rs$/ ? qr/\x27(?:\\.|[^\x27\\\n])\x27/ : qr/\x27(?:\\.|[^\x27\\\n])*\x27|\(\/[^\n]*?\/\w*\)/;
  s{\br(#*)".*?"\1|//[^\n]*|/\*.*?\*/|<!--.*?-->|"(?:\\.|[^"\\])*"|`(?:\\.|[^`\\])*`|$one}{ }gs;
  s{(^|\s)#[^\n]*|\b(name|description): [^\n]*}{ }g if $ARGV =~ /\.(toml|yml)$/;
  s{>[^<]*}{>}g if $ARGV =~ /\.html$/;
  while (/[^\W\d][\w-]*/g) { $total++; print "$ARGV: $&\n" if $& =~ /[^\x00-\x7f]|$ENV{PT}/i }
  END { print "identificadores lidos: $total\n" }'
git -c core.quotepath=off ls-files | LC_ALL=C grep -iE "[^ -~]|$PT" || echo "nomes de arquivo: nada"
```

Saída:

```
identificadores lidos: 62186
nomes de arquivo: nada
```

- Nenhum identificador nem arquivo a renomear. Nada foi trocado nesta rodada.
- Conferência de que a busca enxerga: com `PT='segment(o|s)'` ela lista `segments` em `crates/engine/src/domain/segments.rs` e em outros arquivos.
- `limite` não conta quando vem seguido de `d`, por causa de `limited` e `unlimited`.
- `${...}` dentro de texto entre crases sai junto com o texto.
- As palavras que não estão em `/usr/share/dict/words` (cerca de 600, contando plurais, siglas e nomes de biblioteca) foram lidas à parte: nenhuma em português.
- `git grep -il puxa` devolve só `docs/decisions.md` e este arquivo, que contam a troca.

## Defeito corrigido

**A lista dizia `baixando` por cerca de 70 s depois de a rede cair.** O estado só mudava quando as tentativas acabavam. Agora ele acompanha a chegada de bytes, trecho a trecho.

| Teste em `crates/engine/tests/service.rs` | Sem a correção | Com a correção |
|---|---|---|
| `dropped_connections_stop_saying_downloading_right_away` | falhou: `passou do prazo do teste` | ok |
| `mute_connections_stop_saying_downloading_before_the_silence_deadline` | falhou: `passou do prazo do teste` | ok |
| `single_stream_waiting_to_restart_does_not_say_downloading` | falhou: `passou do prazo do teste` | ok |

Os três rodaram de novo em 25/12/2026, com a correção: ok. Na janela, `stalled_download_says_connecting_and_keeps_the_progress_in_sight` (`crates/app/tests/list.rs`) afirma que a linha diz "conectando", com a porcentagem à vista, e o detalhe, "esperando o servidor responder".

**Prova de mão, 25/12/2026.** Binários de `cargo build`, numa pasta de `mktemp -d /private/tmp/fetchrush-XXXXXX`, com `FETCHRUSH_DIR` dentro dela:

```sh
fetchrush-faults --size 64 --rate 1024        # porta 4759
fetchrush serve --port 4751
fetchrush add http://127.0.0.1:4759/example.bin -o downloads
kill PID_DO_FAULTS                            # aos 3 s
fetchrush list                                # uma vez por segundo, 8 vezes
fetchrush-faults --size 64 --rate 1024        # de volta
```

| Momento | `fetchrush list` |
|---|---|
| antes da queda | `1  baixando    35% de 64,0 MiB     example.bin` |
| as 8 consultas depois da queda, da primeira à última | `1  conectando  35% de 64,0 MiB     example.bin` |
| cerca de 14 s depois da volta | `1  concluído   100% de 64,0 MiB    example.bin` |

SHA-256 do servidor e do arquivo: `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3`. O `serve` saiu com código 0 no Ctrl-C.

## Suíte inteira em 25/12/2026

macOS ARM64: `cargo test -j 4 --workspace --locked`, código 0, **264 passaram, 0 falharam, 3 ignorados** (os longos, que o CI roda à parte). `cargo clippy -j 4 --workspace --all-targets --locked -- -D warnings` e `cargo fmt --check`, código 0.

| Crate | Passaram, por binário de teste |
|---|---|
| `fetchrush-app` | unidade 20, `flow` 7, `frame` 0 (1 ignorado), `images` 14, `list` 18, `screens` 9, `walkthrough` 1 |
| `fetchrush-cli` | unidade 2, `api_cli` 7, `cli` 12, `kill` 8 (1 ignorado), `options` 1 |
| `fetchrush-engine` | unidade 46, `api` 12, `chaos` 0 (1 ignorado), `integrity` 37, `network` 22, `properties` 8, `service` 23 |
| `fetchrush-faults` | unidade 1, `modes` 16 |

## Outras conferências

| Comando | Saída |
|---|---|
| `cargo xtask rules` | 15 retiradas das regras I1 a I9, as 15 pegas por um teste. Resultado em `docs/evidence/rules.json` |
| `cargo test -p fetchrush-engine --test chaos --test properties -- --include-ignored` | código 0 |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | código 0 |
| `cargo fmt --check` | código 0 |

## Mídias

Todas em `site/media/`, carregadas pela página e refeitas nesta rodada, com o nome novo. Nenhuma tela foi montada em editor de imagem.

| Arquivo | Como saiu |
|---|---|
| `window-dark.png`, `window-light.png` | janela real, gravada por ela mesma (`fetchrush-app --print`), com downloads de verdade contra o `fetchrush-faults`: `cargo xtask capture` |
| `fetchrush.mp4`, `fetchrush-poster.png` | `KITTEST_RECORD=1 cargo test -p fetchrush-app --features video --test walkthrough`: interface e motor reais, renderizada fora da tela, o que a legenda do vídeo diz. 4 quadros por segundo, H.264 |
| `screen-*-dark.png`, `screen-*-light.png` | cópias das imagens conferidas por `crates/app/tests/images.rs`: interface real, com lista de exemplo |

O vídeo foi visto, um quadro a cada 4 s. A Gravação de Tela não está liberada neste computador: não há vídeo da janela real.

## Continuam abertos

1. **Falta o teste da janela com o `appassert`.**
2. **`remove` com o Fetchrush aberto manda usar `add`.** Já está nas primeiras tarefas.
3. **O motivo da rede sai com texto do sistema em inglês.** Obtido: `não foi possível falar com o servidor: Connection refused (os error 61)`.
4. **No tema claro, o que falta baixar fica quase preto** (`#141414`) e chama mais que o laranja, na janela e na página. O contraste passa.
5. **Pasta padrão diferente entre comandos.** `add` sem `-o` grava na pasta de downloads do sistema; `download` sem `-o`, na pasta atual. O README não diz.
6. **`cargo run -p` compila de novo depois do `cargo build --release`.**
7. **O teste de ordenação do repositório só clica "Nome".**
8. **Dois commits do histórico têm `Co-Authored-By`** (`88b32a8` e `e2d0175`). O histórico não foi reescrito.

## Caminhos, nomes, processos e temporários

| Conferência | Resultado |
|---|---|
| Caminho absoluto de usuário e nome do dono nos arquivos versionados e nas mídias | nada encontrado |
| Autores e committers | só `edsuuu`, com o e-mail `noreply` do GitHub |
| Portas 4750 a 4759 e processos desta validação | encerrados no fim |

## Depende do dono

1. Publicar em `edsuuu/fetchrush`, ligar o Pages e o "Report a vulnerability", e rodar o CI.
2. Carregar a extensão no navegador dele.
3. VoiceOver e NVDA, e abrir a janela no Windows e no Linux.
4. Desbloquear a tela do Mac e liberar a Gravação de Tela para o terminal, para o teste com o `appassert`.
5. Baixar de um site real.
6. Assinar e notarizar os binários.
