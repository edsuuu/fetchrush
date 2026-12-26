# Fetchrush: validação

Rodada de 26/12/2026, que fecha a branch `work/english`. Tudo em `127.0.0.1`, com arquivos gerados na hora. Quem rodou foram agentes, não uma pessoa. O que não foi repetido traz a data da rodada de onde vem.

| De onde vem a prova | Commit | Sistema | Resultado |
|---|---|---|---|
| `ci`, execução [51885570909](https://github.com/edsuuu/fetchrush/actions/runs/51885570909) | `732272f` | `ubuntu-latest` e `windows-latest` | verde |
| Suíte inteira no Mac, 25/12/2026 | `732272f` | macOS ARM64 (27.2), Rust 1.97.1 | 264 passaram, 0 falharam |
| README seguido à mão, 26/12/2026 | `65c1a85` | macOS ARM64 | seção "Seguindo o README" |
| `page`, execução [51892787270](https://github.com/edsuuu/fetchrush/actions/runs/51892787270) | `fb2fd12` | `ubuntu-latest`; Chromium, Firefox e WebKit | verde |
| `page`, execução [51893889077](https://github.com/edsuuu/fetchrush/actions/runs/51893889077) | `d87912c` | o mesmo | **vermelha**: 126 passaram, 18 falharam, todos em 320 px |
| `page`, execução [51897798355](https://github.com/edsuuu/fetchrush/actions/runs/51897798355) | `65c1a85` | nenhum | **não começou**: o GitHub recusou o job por pagamento ou limite de gastos da conta. Repetida em 26/12/2026, a mesma recusa |
| `page`, execução [51904818939](https://github.com/edsuuu/fetchrush/actions/runs/51904818939) | `2838309` | nenhum | **não começou**: a mesma recusa |

De `732272f` para cá não mudou nada em `crates/`, `extension/` nem nos testes da extensão, então o `ci` verde vale para o código da ponta. A página mudou depois do último `page` verde: a versão atual não está provada.

**Resultado dos 40 critérios:** 39 passou, 0 falhou, 1 não testado (o 32, a página na versão atual).

**Falta uma regra do programa:** o teste da janela com o `appassert` (seção "Regras do programa").

Falta a revisão por uma pessoa.

## Seguindo o README

Em 26/12/2026, depois de `cargo build --release -j 4 --locked` (código 0), com os comandos `cargo run --release -p ...` do README, numa pasta de `/private/tmp/fetchrush-XXXXXX` com `FETCHRUSH_DIR` dentro dela, para não tocar na lista de quem roda.

| Passo | Resultado |
|---|---|
| `git clone https://github.com/edsuuu/fetchrush` | não testado: o repositório é privado |
| `fetchrush-faults --size 64 --rate 1024` | mostrou o endereço em `127.0.0.1:4759` e o SHA-256 `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3` |
| `fetchrush download ... -o downloads`, com Ctrl-C aos 4 s | `erro: pausado; rode o mesmo comando para continuar`, código 130, só `example.bin.fetchrush` na pasta, `pausado 42%` na lista |
| o mesmo comando de novo | continuou e terminou, código 0 |
| `shasum -a 256 downloads/example.bin` | `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3`, igual ao do servidor |
| o mesmo comando pela terceira vez | baixou outra cópia; na pasta, `example (1).bin` e `example.bin` |
| `download` sem `-o` | gravou na pasta atual |
| `add` de um `.bin` e um `.zip` sem `-o`, e `serve --no-api --until-done`, com `HOME` numa pasta temporária | `Downloads/example.bin` e `Downloads/Compactados/example.zip` |
| `remove 1` | código 0 |
| `serve --port 4751` aberto e, noutro processo, `download` e `remove` | código 3 nos dois: ``erro: o Fetchrush já está aberto nesta pasta de dados; use `fetchrush add <URL>` ou feche a outra instância`` |
| `add` e `list` com o `serve` aberto | entrou; `baixando 40%` |
| Ctrl-C no `serve` | código 0 |
| Servidor que cai e volta | de 25/12/2026: seção "Defeito corrigido" |
| Janela aberta e, noutro terminal, `download` e `add` | de 23/12/2026: `download` saiu com código 3 e o `add` entrou |
| Queda de mais de 2 min | de 23/12/2026: o download foi para `na fila`, com o motivo, e concluiu quando o servidor voltou |
| Colar o endereço em **Adicionar**, na janela | coberto só pelos testes de tela; não foi clicado à mão |
| Instalação no Windows e no Linux | o `ci` compila a versão final numa máquina limpa de cada sistema e guarda os binários. Ninguém seguiu o README à mão neles |

## Critérios

Os nomes e a marca `ok` vêm da saída dos comandos. Onde o comando é `cargo test --workspace`, o teste passou no macOS em 25/12/2026 e está `ok` no log do `ci` 51885570909, no Linux e no Windows: os 64 nomes foram conferidos no log, um a um. As outras provas dizem onde e quando rodaram.

| Nº | O que é | Marca | Comando | Saída |
|---|---|---|---|---|
| 1 | 64 MiB em 8 trechos, SHA igual | **passou** | `cargo test --workspace` | `criterion_01_64_mib_file_in_8_segments ... ok` |
| 2 | servidor corta toda resposta | **passou** | `cargo test --workspace` | `criterion_02_server_that_cuts_every_response ... ok` |
| 3 | servidor ignora `Range`; lista mostra "não retoma" | **passou** | `cargo test --workspace` | `criterion_03_server_that_ignores_range ... ok`; `criterion_03_the_person_is_told_it_does_not_resume ... ok` |
| 4 | arquivo muda, `If-Range` honrado | **passou** | `cargo test --workspace` | `criterion_04_file_that_changes_with_if_range_honored ... ok` |
| 5 | arquivo muda, `If-Range` ignorado | **passou** | `cargo test --workspace` | `criterion_05_file_that_changes_with_if_range_ignored ... ok` |
| 6 | servidor mente o tamanho (a, b, c) | **passou** | `cargo test --workspace` | `criterion_06a_server_that_announces_more_than_it_has ... ok`; `criterion_06b_content_range_with_wrong_start_writes_nothing ... ok`; `criterion_06b_content_range_with_wrong_total_never_completes_with_wrong_content ... ok`; `criterion_06c_segment_excess_is_discarded ... ok` |
| 7 | SIGKILL 20 vezes; no Windows, `TerminateProcess` | **passou** | `cargo test -p fetchrush-cli --test kill -- --include-ignored` | `criterion_07_killed_20_times_at_random_moments ... ok` e `9 passed; 0 failed` no `ci` 51885570909: em 57,27 s no `windows-latest` e em 56,96 s no `ubuntu-latest`. No macOS, 56,49 s em 24/12/2026 |
| 8 | sem validador forte | **passou** | `cargo test --workspace` | `criterion_08_without_a_strong_validator_uses_one_connection_and_restarts_from_zero ... ok` |
| 9 | só existe `.fetchrush` até o fim | **passou** | `cargo test --workspace` | `criterion_09_only_the_partial_exists_until_the_end ... ok` |
| 10 | nome ocupado vira `nome (1).ext` | **passou** | `cargo test --workspace` e `fetchrush download` duas vezes na mesma pasta | `criterion_10_taken_name_becomes_name_1 ... ok`; `criterion_10_name_taken_during_the_download_is_not_overwritten ... ok`; na pasta: `example (1).bin` e `example.bin` |
| 11 | 8 conexões em até 1/4 do tempo de 1 | **passou** | `cargo test --workspace` | `criterion_11_eight_connections_are_4_times_faster_than_one ... ok`. `cargo xtask measure`, em release, no macOS em 24/12/2026: 4,30 s com 8 conexões e 32,51 s com 1, 7,57 vezes. É a medida publicada |
| 12 | divisão dinâmica | **passou** | `cargo test --workspace` | `criterion_12_free_connection_takes_the_last_half_of_the_late_segment ... ok` |
| 13 | limite global, mudado durante o download | **passou** | `cargo test --workspace` | `criterion_13_global_limit_applies_to_the_sum_and_changes_at_once ... ok` |
| 14 | teto de conexões e 429/503 | **passou** | `cargo test --workspace` | `criterion_14_the_server_never_sees_extra_connections ... ok`; `criterion_14_server_refusing_extra_connections_goes_on_with_the_working_ones ... ok` |
| 15 | fila com 2 simultâneos; iniciar e parar | **passou** | `cargo test --workspace` | `criterion_15_the_queue_never_exceeds_2_active_and_stopping_keeps_progress ... ok`; `queue_of_two_never_exceeds_two_and_stops_and_resumes_by_keyboard ... ok` |
| 16 | agenda | **passou** | `cargo test --workspace` | `criterion_16_the_schedule_starts_and_stops_the_queue_on_time ... ok`; `time_saved_on_the_screen_starts_the_stopped_queue ... ok` |
| 17 | categorias e nomes maliciosos | **passou** | `cargo test --workspace` | `criterion_17_each_category_has_its_folder ... ok`; `criterion_17_server_name_stays_in_the_folder_and_the_category_picks_the_subfolder ... ok`; `zip_goes_to_archives_new_category_works_and_malicious_name_stays_inside ... ok` |
| 18 | fechar e abrir mantém tudo | **passou** | `cargo test --workspace` | `criterion_18_closing_and_opening_keeps_all ... ok` |
| 19 | lote de 20 com linha inválida | **passou** | `cargo test --workspace` | `twenty_pasted_lines_become_twenty_downloads_and_an_invalid_line_holds_the_batch ... ok` |
| 20 | colunas da lista e ordenação por qualquer uma | **passou** | `cargo test --workspace` e um teste temporário de 24/12/2026 que clica as 7 colunas (o do repositório só clica "Nome") | `row_tells_status_progress_speed_time_and_reason ... ok`; `column_click_sorts_and_the_filter_leaves_no_hidden_selection ... ok`; `qa_sete_colunas ... ok`: as 7 colunas mudaram a ordem nos dois cliques, "Fila" com três valores diferentes |
| 21 | tudo por teclado, foco visível, controles com nome | **passou** | `cargo test --workspace` | `every_action_works_with_tab_and_space_only ... ok`; `no_unnamed_control_in_any_status ... ok`; "Abrir pasta" chamou `open -R <folder>/example.iso` num teste temporário de 23/12, não repetido (o código dela não mudou). O Finder não foi aberto e o VoiceOver não foi usado |
| 22 | telas, larguras, temas, 5.000 itens, quadro e contraste | **passou** | `cargo test --workspace` e `cargo test -p fetchrush-app --release --test frame -- --ignored` | `five_thousand_items_draw_only_the_visible_rows ... ok`; `median_frame_with_five_thousand_items ... ok`; no macOS em 24/12/2026, mediana 0,81 ms e p95 9,26 ms em 240 quadros, com o Mac dividido com outros projetos. Mede eventos, tela e malha na CPU: o desenho na placa de vídeo não entra; imagens em `docs/evidence/design/app-*.png` |
| 23 | painel de detalhe | **passou** | `cargo xtask capture` | imagens da janela real refeitas em 26/12/2026, em `site/media/window-*.png`: 8 trechos, velocidade de cada um, "retoma de onde parou", endereço e pasta |
| 24 | CLI com o mesmo motor, erro em uma linha, Ctrl-C | **passou** | `cargo test --workspace` e os comandos do README | `criterion_24_add_remove_serve_and_list ... ok`; `criterion_24_ctrl_c_pauses_cleanly_and_running_again_resumes ... ok`; `criterion_24_wrong_argument_prints_one_line ... ok`. O Ctrl-C de verdade roda também no Windows: os quatro testes `criterion_24_ctrl_c_*` estão `ok` no `windows-latest` nas quatro execuções do `ci`: 51869245494, 51873239098, 51876738212 e 51885570909 |
| 25 | API local | **passou** | `cargo test --workspace` | `criterion_25_only_the_token_holder_with_the_right_host_and_no_site_gets_in ... ok`; `criterion_25_oversized_body_bad_url_and_bad_request_create_no_download ... ok`; `listens_only_on_127_0_0_1_and_the_token_file_belongs_to_the_owner ... ok` |
| 26 | extensão. O uso no navegador do dono depende dele | **passou** | `npx playwright test --project extension-api --project extension` | No `ci` 51885570909: `16 passed (25.7s)` no `ubuntu-latest` e `16 passed (28.5s)` no `windows-latest`. São 15 com o `chrome` simulado contra a API de verdade e 1 com a extensão carregada no Chromium: `no navegador de verdade: opções, dúvida, troca e API fora do ar` |
| 27 | HTTPS com `--ca` | **passou** | `cargo test --workspace` | `criterion_27_https_with_a_test_authority ... ok`; `criterion_27_unknown_certificate_is_refused_without_retrying ... ok` |
| 28 | endereços e redirecionamentos recusados | **passou** | `cargo test --workspace` | `criterion_28_redirect_from_https_to_http_is_refused ... ok`; `criterion_28_ten_redirects_pass_and_eleven_do_not ... ok`; `criterion_28_redirect_to_password_or_other_scheme_never_reaches_the_journal ... ok` |
| 29 | página no lugar do arquivo (a, b) | **passou** | `cargo test --workspace` | `criterion_29a_size_different_from_the_browser_ends_in_error_without_file ... ok`; `criterion_29b_page_instead_of_the_file ... ok`; `criterion_29b_login_page_from_the_context_menu_ends_in_error_without_file ... ok` |
| 30 | suíte no macOS, check no Windows e CI | **passou**, menos o macOS no CI | `cargo test --workspace`, `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` e o `ci` | macOS ARM64, 25/12/2026: 264 passaram, 0 falharam, 3 ignorados. O check do Windows saiu com código 0, em 25/12/2026. `ci` 51885570909 verde em `ubuntu-latest` e em `windows-latest`, com 250 passaram, 0 falharam e 3 ignorados em cada um (as 14 comparações de imagem só existem no macOS). `fetchrush.exe` e `fetchrush-app.exe` saíram no artefato `fetchrush-Windows`. O macOS no CI não rodou: o minuto custa dez vezes mais, e ele só entra em execução manual |
| 31 | seguir o README do zero | **passou** | seção "Seguindo o README", acima | SHA igual. Quem seguiu foi um agente, não uma pessoa, com o código da pasta do projeto no lugar do `git clone` |
| 32 | página sem build, produto na primeira dobra, 375, 768 e 1440 px | **não testado** na versão atual | `npx playwright test --project chromium --project firefox --project webkit`, no `page`, e leitura das fotos | A página refeita passou inteira em `fb2fd12` (51892787270): `132 passed`, `6 skipped`. Depois a letra cresceu, e em `d87912c` (51893889077) saiu `126 passed`, `18 failed`, `6 skipped`: 375, 768 e 1440 px passaram, e em 320 px o nome do arquivo quebrava em duas linhas na prateleira (`quebrou em duas linhas: teste-32mib.bin`). As fotos de 375 a 1920 px dessa execução foram lidas: a prateleira com o download medido está na primeira dobra. O conserto (`1a78b06`) e o respiro do botão (`ee69a71`) nunca rodaram num navegador, porque o GitHub não iniciou o job |
| 33 | licença, NOTICE, arquivos da comunidade | **passou** | `test -s` em cada arquivo, 26/12/2026 | `LICENSE` (Apache 2.0), `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, dois modelos de issue, modelo de PR e `docs/first-tasks.md` (7 tarefas) |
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
| Página no Playwright em Chromium, Firefox e WebKit, a 320, 375, 768, 1024, 1440 e 1920 px, nos dois temas, com e sem movimento reduzido, no repositório | **não testado** na versão atual | o teste está em `qa/site.spec.ts`. Última verde: 51892787270, sobre `fb2fd12`, `132 passed`, `6 skipped` (dois casos de teclado e o das medidas, que só rodam no Chromium). Ver o critério 32 |
| A mesma suíte no CI | **passou** para o código; **não testado** para a página atual | `ci` 51885570909 verde em `ubuntu-latest` e `windows-latest`; `page` 51897798355 e 51904818939 não começaram |
| Janela testada com o `appassert`, em vários tamanhos e nos dois temas | **não testado** | não há teste no repositório. O `appassert` pede a tela desbloqueada. As telas são cobertas pelo `egui_kittest`, em 760, 1100 e 1440 px, nos dois temas, e a janela real pelas imagens do `--print` |
| Código em inglês | **passou** | ver "Nomes em inglês" |
| Uma linguagem por projeto | **passou** | Rust; TypeScript só nos testes do Playwright; HTML, CSS e JavaScript só no que o navegador roda (`site/` e `extension/`). `git ls-files` não lista `.py`, `.sh`, `.swift` nem `.mjs` |

### Nomes em inglês

Rodado em 26/12/2026 sobre `65c1a85`, na raiz do repositório. Lê os arquivos de código versionados, tira comentários e textos entre aspas (e o texto corrido do HTML, os `name:` dos workflows e as expressões regulares dos testes, que citam mensagens) e mostra cada identificador com acento ou com um radical do código antigo. A última linha faz o mesmo com o nome de todos os arquivos.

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
identificadores lidos: 63405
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
| `cargo xtask rules`, no macOS em 24/12/2026 | 15 retiradas das regras I1 a I9, as 15 pegas por um teste. Resultado em `docs/evidence/rules.json` |
| `cargo test -p fetchrush-engine --test chaos --test properties -- --include-ignored` | `ci` 51885570909, em cada sistema: `chaos` com `1 passed; 0 failed` e `properties` com `8 passed; 0 failed` |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` e `cargo fmt --check` | código 0 no macOS em 25/12/2026 e nos dois sistemas do `ci` 51885570909 |
| `node --test qa/shelf.test.ts` | 5 passaram, 0 falharam, na execução 51893889077 |

## Mídias

Todas em `site/media/` e carregadas pela página. As imagens foram refeitas em 26/12/2026, e o vídeo é de 24/12/2026. Nenhuma tela foi montada em editor de imagem.

| Arquivo | Como saiu |
|---|---|
| `window-dark.png`, `window-light.png` | janela real, gravada por ela mesma (`fetchrush-app --print`), com downloads de verdade contra o `fetchrush-faults`: `cargo xtask capture` |
| `fetchrush.mp4`, `fetchrush-poster.png` | `KITTEST_RECORD=1 cargo test -p fetchrush-app --features video --test walkthrough`: interface e motor reais, renderizada fora da tela, o que a legenda do vídeo diz. 4 quadros por segundo, H.264 |
| `screen-*-dark.png`, `screen-*-light.png` | cópias das imagens conferidas por `crates/app/tests/images.rs`: interface real, com lista de exemplo |

O vídeo foi visto, um quadro a cada 4 s. A Gravação de Tela não está liberada neste computador: não há vídeo da janela real.

## Continuam abertos

1. **A página atual não passou no `page`.** Com o GitHub liberado: `gh run rerun 51904818939 -R edsuuu/fetchrush`, conferir os três navegadores, ler as fotos de 320, 375 e 768 px (dobra, prateleira e botão "Derrubar a rede") e o vídeo nas fotos `-full`, e pôr o resultado no critério 32.
2. **Não há foto da página em `docs/evidence/design/`.** As nove que estavam lá eram da página antiga e foram apagadas em 26/12/2026. As novas saem do artefato `page-photos` da primeira execução verde, com os nomes que o `CONTRIBUTING.md` diz. As de 51893889077 não servem: a imagem da janela nelas ainda traz o nome antigo do projeto.
3. **A janela do aplicativo não foi refeita pela ficha do programa.** Faltam as raias de 56 px, as abas de categoria, a régua de fila e agenda e a Kanit nos números.
4. **Falta o teste da janela com o `appassert`.**
5. **Ninguém abriu a janela no Windows nem no Linux.** Neles a prova é a dos testes automáticos.
6. **Leitor de tela não foi usado**, nem na janela nem na página.
7. **`remove` com o Fetchrush aberto sai com código 3 e manda usar `add`.** Falta a remoção pela API. Está nas primeiras tarefas.
8. **O motivo da rede sai com texto do sistema em inglês.** Obtido: `não foi possível falar com o servidor: Connection refused (os error 61)`.
9. **No tema claro da janela, o que falta baixar fica quase preto** (`#141414`) e chama mais que o laranja. O contraste passa.
10. **`cargo run -p` compila de novo depois do `cargo build --release`.**
11. **O teste de ordenação do repositório só clica "Nome".**
12. **`work/english` está no gatilho do `ci.yml` e do `page.yml`.** Tirar quando a branch for juntada.

## Caminhos, segredos, autores e temporários

Rodado em 26/12/2026, na raiz do repositório.

| Conferência | Comando | Saída |
|---|---|---|
| Caminho de usuário | `git grep -nIE "/U[s]ers/"` | nada, código 1 |
| E-mail | `git grep -nIE "[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}"` | só endereços de teste em `exemplo.org`, em `crates/app/src/screens/add.rs` e `crates/app/tests/images.rs` |
| Chave e token | `git grep -nIE "gh[pousr]_[A-Za-z0-9]{20,}\|github_pat_[A-Za-z0-9]\|AKIA[0-9A-Z]{16}\|BEGIN [A-Z ]*PRIVATE KEY"`, e o mesmo padrão em `git log --all -p` | nada |
| Arquivo de segredo | `git ls-files \| grep -iE '(^\|/)\.env\|\.pem$\|\.key$\|\.p12$'` | nada |
| Autores | `git log --format='%an <%ae>' origin/main..HEAD \| sort -u` | só `edsuuu`, com o e-mail `noreply` do GitHub |
| Coautor em todo o histórico enviado | `git log HEAD --format=%B \| grep -ci co-authored` | `0`. Os commits `88b32a8` e `e2d0175`, que a rodada anterior citava, só existem em `refs/original` do computador de quem reescreveu o histórico, em 24/12/2026, antes do primeiro envio. O GitHub responde `No commit found` para os dois |
| Portas 4750 a 4759 | `lsof -nP -iTCP:4750-4759 -sTCP:LISTEN` | nada, com tudo encerrado |

## Depende do dono

1. Resolver o pagamento ou o limite de gastos do GitHub (Settings, "Billing & plans"). Sem isso nenhum workflow roda.
2. Abrir o repositório, ligar o Pages e o "Report a vulnerability".
3. Carregar a extensão no navegador dele.
4. VoiceOver e NVDA, e abrir a janela no Windows e no Linux.
5. Desbloquear a tela do Mac e liberar a Gravação de Tela para o terminal, para o teste com o `appassert`.
6. Baixar de um site real.
7. Assinar e notarizar os binários.
