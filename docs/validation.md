# Fetchrush: validação

Rodada de 26/12/2026, que fecha a branch `work/english`. Tudo em `127.0.0.1`, com arquivos gerados na hora. Quem rodou foram agentes, não uma pessoa. O que não foi repetido traz a data da rodada de onde vem.

| De onde vem a prova | Commit | Sistema | Resultado |
|---|---|---|---|
| `ci`, execução [51885570909](https://github.com/edsuuu/fetchrush/actions/runs/51885570909) | `732272f` | `ubuntu-latest` e `windows-latest` | verde |
| `ci`, execução [51907939162](https://github.com/edsuuu/fetchrush/actions/runs/51907939162) | `e842660` | o mesmo | verde |
| Suíte inteira no Mac, 25/12/2026 | `732272f` | macOS ARM64 (27.2), Rust 1.97.1 | 264 passaram, 0 falharam |
| README seguido à mão, 26/12/2026 | `65c1a85` | macOS ARM64 | seção "Seguindo o README" |
| `page`, execução [51904818939](https://github.com/edsuuu/fetchrush/actions/runs/51904818939) | `2838309` | `ubuntu-latest`; Chromium, Firefox e WebKit | **vermelha**: 136 passaram, 8 falharam, todos em 320 px |
| `page`, execução [51907940311](https://github.com/edsuuu/fetchrush/actions/runs/51907940311) | `e842660` | o mesmo | verde |

Depois de `e842660` só mudaram documentos, fotos e o gatilho dos dois workflows. `ci` e `page` passaram nesse mesmo commit.

**Resultado dos 40 critérios:** 40 passou, 0 falhou. No 30, o macOS passou no computador e, com a janela nova, também no CI.

**Falta uma regra do programa:** o teste da janela com o `appassert` (seção "Regras do programa").

Falta a revisão por uma pessoa.

## Janela nova (26/12/2026, depois da tabela acima)

Branch `work/window-design`: a janela refeita pela ficha, o `remove` com o app aberto e os motivos de rede em português. Nada foi compilado nem aberto no Mac do dono: tudo rodou no GitHub.

| De onde vem a prova | Commit | Sistema | Resultado |
|---|---|---|---|
| `ci`, execução [51976135939](https://github.com/edsuuu/fetchrush/actions/runs/51976135939) | `396e045` | `ubuntu-latest` e `windows-latest` | verde, 259 passaram e 3 ignorados na suíte |
| `ci`, execução [51978341859](https://github.com/edsuuu/fetchrush/actions/runs/51978341859), com a opção `macos` | `eb05b6c` | `macos-latest` (macOS 26 ARM64) e `ubuntu-latest` | verde nos dois. No macOS, 274 passaram e 3 ignorados, com as 15 comparações de imagem |
| A mesma execução | `eb05b6c` | `windows-latest` | **vermelha**: `queue_of_two_never_exceeds_two_and_stops_and_resumes_by_keyboard` parou a fila antes de haver progresso gravado. O teste agora espera o progresso |
| `ci`, execução [51978347804](https://github.com/edsuuu/fetchrush/actions/runs/51978347804) | `eb05b6c` | `windows-latest` | **vermelha**: `rule_i1_pauses_at_random_points` e `rule_i5_file_that_changes_while_paused_is_never_patched` terminaram o download antes da pausa. O motor de download não mudou nesta branch, e os dois passaram na execução 51976135939 |
| `ci`, execuções [51981666423](https://github.com/edsuuu/fetchrush/actions/runs/51981666423) e [51983202915](https://github.com/edsuuu/fetchrush/actions/runs/51983202915) | `6371737` e `d0f3bd8` | o mesmo | Linux verde. Windows **vermelho**: na primeira, o Ctrl-C de `criterion_24_ctrl_c_with_the_file_just_completed_does_not_repeat_it` chegou depois de o processo sair; na segunda, três testes de velocidade (`criterion_11` e dois `criterion_13`) |
| A execução 51983202915, com o Windows repetido sem mudar o código | `d0f3bd8` | `ubuntu-latest` e `windows-latest` | verde |
| `ci` na `main`, para comparar: [51984842421](https://github.com/edsuuu/fetchrush/actions/runs/51984842421) | `80621b3` | os mesmos | verde |
| `ci`, execução [51990693885](https://github.com/edsuuu/fetchrush/actions/runs/51990693885), só com o teste novo | `e0a3b32` | `ubuntu-latest` | **vermelha**, como esperado: com a lista rolada até o fim, filtrar fechava a janela (`range start index 6 out of range for slice of length 1`). Defeito desta branch, achado na revisão |
| `ci`, execução [51991185182](https://github.com/edsuuu/fetchrush/actions/runs/51991185182), com a correção | `269148f` | `ubuntu-latest` e `windows-latest` | verde. `list_that_shrinks_while_scrolled_to_the_end_keeps_rows_in_sight` rola até o fim e filtra em três listas, e depois remove quase tudo |
| `ci`, execução manual [51994173989](https://github.com/edsuuu/fetchrush/actions/runs/51994173989), com a opção `macos` | `982e515` | `ubuntu-latest` e `macos-latest` | verde nos dois. No macOS, 293 passaram e 3 ignorados |
| A mesma execução, nas duas tentativas | `982e515` | `windows-latest` | **vermelha**: na primeira caiu `busy_port_becomes_a_warning_and_changing_the_port_fixes_it`, que não achou o botão "Copiar token"; na segunda, outra vez `rule_i1_pauses_at_random_points` e `rule_i5_file_that_changes_while_paused_is_never_patched`. No mesmo commit, a execução [51994181120](https://github.com/edsuuu/fetchrush/actions/runs/51994181120) do PR passou no Windows |
| `ci`, execuções [51998154180](https://github.com/edsuuu/fetchrush/actions/runs/51998154180) e [51999668937](https://github.com/edsuuu/fetchrush/actions/runs/51999668937), só com os testes novos | `c713269` e `7459c46` | `ubuntu-latest` | **vermelhas**, como esperado: a API devolvia `invalid peer certificate: UnknownIssuer`, e a régua não pedia quadro nenhum com a janela parada |
| `ci`, execução [52001361191](https://github.com/edsuuu/fetchrush/actions/runs/52001361191), com as correções | `b1347ae` | `ubuntu-latest` e `windows-latest` | Linux verde, 282 passaram e 3 ignorados. Windows **vermelho**, outra vez em `rule_i1` e `rule_i5` |
| `ci`, execução manual [52003299983](https://github.com/edsuuu/fetchrush/actions/runs/52003299983), com a opção `macos` | `a8174af` | `macos-latest` e `ubuntu-latest` | macOS verde: 297 passaram e 3 ignorados, com as comparações de imagem. Linux **vermelho** em `busy_port_becomes_a_warning_and_changing_the_port_fixes_it` |
| `ci`, execução [52003289870](https://github.com/edsuuu/fetchrush/actions/runs/52003289870) do PR | `a8174af` | `ubuntu-latest` e `windows-latest` | Linux verde. Windows **vermelho** em `rule_i1` e `rule_i5` |
| Imagens com o trecho estreito à vista: `ci`, execução [52001371876](https://github.com/edsuuu/fetchrush/actions/runs/52001371876), com a opção `images` | `b1347ae` | `macos-latest` | 22 imagens mudaram, só em volta do trecho estreito (comparação pixel a pixel). A barra foi vista em 760, 1100 e 1440 px antes de entrar no repositório |
| `page`, execução [51983202893](https://github.com/edsuuu/fetchrush/actions/runs/51983202893), de onde vêm as fotos da página | `d0f3bd8` | `ubuntu-latest` | verde |
| Imagens, janela real e vídeo: `ci`, execução [51976129708](https://github.com/edsuuu/fetchrush/actions/runs/51976129708), com a opção `images` | `396e045` | `macos-latest` | geradas, baixadas e lidas antes de entrar no repositório |

O que foi visto nas imagens, e corrigido por causa delas:

- o esfumado do egui parecia degradê na barra do último download da lista;
- a barra cheia de um concluído chamava mais que a de quem ainda baixava;
- em 760 px sobravam sete letras do nome, a sexta aba caía para outra linha e o número de "Com erro" ficava embaixo do botão de ordem;
- das oito conexões, só quatro apareciam sem rolar;
- `11` saía `1 1`, e o número 21 da régua ficava embaixo do horário de agora.

## Seguindo o README

Em 26/12/2026, depois de `cargo build --release -j 4 --locked` (código 0), com os comandos `cargo run --release -p ...` do README, numa pasta de `/private/tmp/fetchrush-XXXXXX` com `FETCHRUSH_DIR` dentro dela, para não tocar na lista de quem roda.

| Passo | Resultado |
|---|---|
| `git clone https://github.com/edsuuu/fetchrush` | código 0, sem senha, em 26/12/2026 |
| `fetchrush-faults --size 64 --rate 1024` | mostrou o endereço em `127.0.0.1:4759` e o SHA-256 `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3` |
| `fetchrush download ... -o downloads`, com Ctrl-C aos 4 s | `erro: pausado; rode o mesmo comando para continuar`, código 130, só `example.bin.fetchrush` na pasta, `pausado 42%` na lista |
| o mesmo comando de novo | continuou e terminou, código 0 |
| `shasum -a 256 downloads/example.bin` | `fad3a28c49030ede8d0614b2b6d7b670cc38bcdb5ba779d3ce1a56f278abc8f3`, igual ao do servidor |
| o mesmo comando pela terceira vez | baixou outra cópia; na pasta, `example (1).bin` e `example.bin` |
| `download` sem `-o` | gravou na pasta atual |
| `add` de um `.bin` e um `.zip` sem `-o`, e `serve --no-api --until-done`, com `HOME` numa pasta temporária | `Downloads/example.bin` e `Downloads/Compactados/example.zip` |
| `remove 1` | código 0 |
| `serve --port 4751` aberto e, noutro processo, `download` | código 3: ``erro: o Fetchrush já está aberto nesta pasta de dados; use `fetchrush add <URL>` ou feche a outra instância`` |
| `remove` com o `serve` aberto | naquela rodada, código 3. Desde a branch `work/window-design` ele remove pela API de quem está aberto: `criterion_39_remove_uses_the_api_of_the_folder_holder ... ok`. Não foi repetido à mão |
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
| 11 | 8 conexões em até 1/4 do tempo de 1 | **passou** | `cargo test --workspace` | `criterion_11_eight_connections_are_4_times_faster_than_one ... ok`: 32 s com 1 conexão e 4 s com 8, contados no servidor de teste, sem o relógio do computador. `cargo xtask measure`, em release, no macOS em 24/12/2026: 4,30 s com 8 conexões e 32,51 s com 1, 7,57 vezes. É a medida publicada |
| 12 | divisão dinâmica | **passou** | `cargo test --workspace` | `criterion_12_free_connection_takes_the_last_half_of_the_late_segment ... ok` |
| 13 | limite global, mudado durante o download | **passou** | `cargo test --workspace` | `criterion_13_global_limit_applies_to_the_sum_and_changes_at_once ... ok` |
| 14 | teto de conexões e 429/503 | **passou** | `cargo test --workspace` | `criterion_14_the_server_never_sees_extra_connections ... ok`; `criterion_14_server_refusing_extra_connections_goes_on_with_the_working_ones ... ok` |
| 15 | fila com 2 simultâneos; iniciar e parar | **passou** | `cargo test --workspace` | `criterion_15_the_queue_never_exceeds_2_active_and_stopping_keeps_progress ... ok`; `queue_of_two_never_exceeds_two_and_stops_and_resumes_by_keyboard ... ok` |
| 16 | agenda | **passou** | `cargo test --workspace` | `criterion_16_the_schedule_starts_and_stops_the_queue_on_time ... ok`; `time_saved_on_the_screen_starts_the_stopped_queue ... ok` |
| 17 | categorias e nomes maliciosos | **passou** | `cargo test --workspace` | `criterion_17_each_category_has_its_folder ... ok`; `criterion_17_server_name_stays_in_the_folder_and_the_category_picks_the_subfolder ... ok`; `zip_goes_to_archives_new_category_works_and_malicious_name_stays_inside ... ok` |
| 18 | fechar e abrir mantém tudo | **passou** | `cargo test --workspace` | `criterion_18_closing_and_opening_keeps_all ... ok` |
| 19 | lote de 20 com linha inválida | **passou** | `cargo test --workspace` | `twenty_pasted_lines_become_twenty_downloads_and_an_invalid_line_holds_the_batch ... ok` |
| 20 | dados da lista e ordenação por qualquer um | **passou** | `cargo test --workspace` | `row_tells_status_progress_speed_time_and_reason ... ok`; `choosing_an_order_sorts_and_the_filter_leaves_no_hidden_selection ... ok`, que escolhe as 7 ordens do menu; `sorts_by_any_column_both_ways_and_without_sorting_keeps_arrival_order ... ok`, com valores diferentes em cada uma |
| 21 | tudo por teclado, foco visível, controles com nome | **passou** | `cargo test --workspace` | `every_action_works_with_tab_and_space_only ... ok`; `no_unnamed_control_in_any_status ... ok`; "Abrir pasta" chamou `open -R <folder>/example.iso` num teste temporário de 23/12, não repetido (o código dela não mudou). O Finder não foi aberto e o VoiceOver não foi usado |
| 22 | telas, larguras, temas, 5.000 itens, quadro e contraste | **passou** | `cargo test --workspace` e `cargo test -p fetchrush-app --release --test frame -- --ignored` | `five_thousand_items_draw_only_the_visible_rows ... ok`; `median_frame_with_five_thousand_items ... ok`; com a janela nova, no `macos-latest` da execução [51980426075](https://github.com/edsuuu/fetchrush/actions/runs/51980426075), mediana 1,03 ms, p95 7,76 ms e pior quadro 19,88 ms em 240 quadros. Mede eventos, tela e malha na CPU: o desenho na placa de vídeo não entra; imagens em `docs/evidence/design/app-*.png` |
| 23 | detalhe, dentro da faixa | **passou** | `cargo xtask capture`, na execução 51976129708 | janela real em `docs/evidence/design/window-*.png`: 8 trechos, velocidade de cada um, "retoma de onde parou", endereço e pasta |
| 24 | CLI com o mesmo motor, erro em uma linha, Ctrl-C | **passou** | `cargo test --workspace` e os comandos do README | `criterion_24_add_remove_serve_and_list ... ok`; `criterion_24_ctrl_c_pauses_cleanly_and_running_again_resumes ... ok`; `criterion_24_wrong_argument_prints_one_line ... ok`. O Ctrl-C de verdade roda também no Windows: os quatro testes `criterion_24_ctrl_c_*` estão `ok` no `windows-latest` nas quatro execuções do `ci`: 51869245494, 51873239098, 51876738212 e 51885570909 |
| 25 | API local | **passou** | `cargo test --workspace` | `criterion_25_only_the_token_holder_with_the_right_host_and_no_site_gets_in ... ok`; `criterion_25_oversized_body_bad_url_and_bad_request_create_no_download ... ok`; `listens_only_on_127_0_0_1_and_the_token_file_belongs_to_the_owner ... ok` |
| 26 | extensão. O uso no navegador do dono depende dele | **passou** | `npx playwright test --project extension-api --project extension` | No `ci` 51885570909: `16 passed (25.7s)` no `ubuntu-latest` e `16 passed (28.5s)` no `windows-latest`. São 15 com o `chrome` simulado contra a API de verdade e 1 com a extensão carregada no Chromium: `no navegador de verdade: opções, dúvida, troca e API fora do ar` |
| 27 | HTTPS com `--ca` | **passou** | `cargo test --workspace` | `criterion_27_https_with_a_test_authority ... ok`; `criterion_27_unknown_certificate_is_refused_without_retrying ... ok` |
| 28 | endereços e redirecionamentos recusados | **passou** | `cargo test --workspace` | `criterion_28_redirect_from_https_to_http_is_refused ... ok`; `criterion_28_ten_redirects_pass_and_eleven_do_not ... ok`; `criterion_28_redirect_to_password_or_other_scheme_never_reaches_the_journal ... ok` |
| 29 | página no lugar do arquivo (a, b) | **passou** | `cargo test --workspace` | `criterion_29a_size_different_from_the_browser_ends_in_error_without_file ... ok`; `criterion_29b_page_instead_of_the_file ... ok`; `criterion_29b_login_page_from_the_context_menu_ends_in_error_without_file ... ok` |
| 30 | suíte no macOS, check no Windows e CI | **passou**, menos o macOS no CI | `cargo test --workspace`, `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` e o `ci` | macOS ARM64, 25/12/2026: 264 passaram, 0 falharam, 3 ignorados. O check do Windows saiu com código 0, em 25/12/2026. `ci` 51885570909 verde em `ubuntu-latest` e em `windows-latest`, com 250 passaram, 0 falharam e 3 ignorados em cada um (as 14 comparações de imagem só existem no macOS). `fetchrush.exe` e `fetchrush-app.exe` saíram no artefato `fetchrush-Windows`. O macOS no CI não rodou: ele só entra em execução manual, com a opção ligada |
| 31 | seguir o README do zero | **passou** | seção "Seguindo o README", acima | SHA igual. Quem seguiu foi um agente, não uma pessoa, com o código da pasta do projeto no lugar do `git clone` |
| 32 | página sem build, produto na primeira dobra, 375, 768 e 1440 px | **passou** | `npx playwright test --project chromium --project firefox --project webkit`, no `page`, e leitura das fotos | Execução 51907940311, sobre `e842660`: `144 passed`, `6 skipped`, nenhuma falha. Chromium 50; Firefox 47 e WebKit 47, com 3 pulados em cada (dois de teclado e o das medidas, que só rodam no Chromium). As fotos do Chromium foram lidas em 320, 375, 768 e 1440 px, nos dois temas, e a prateleira caída, retomando, recomeçada, com erro e com dois downloads em 320, 375 e 1440 px, num tema por largura: a prateleira com o download medido está na primeira dobra, nenhum texto cortado e nenhum nome em duas linhas. A execução anterior (51904818939) falhou em 320 px no Chromium e no WebKit: `comando passa do bloco`. Pela conta, o espaço no fim de `cargo run --release` passava 0,8 px da margem interna, e ela foi de 20 para 16 px nessa largura |
| 33 | licença, NOTICE, arquivos da comunidade | **passou** | `test -s` em cada arquivo, 26/12/2026 | `LICENSE` (Apache 2.0), `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, dois modelos de issue, modelo de PR e `docs/first-tasks.md` (7 tarefas) |
| 34 | tamanhos de borda e sem tamanho (a a d) | **passou** | `cargo test --workspace` | `criterion_34a_edge_sizes ... ok`; `criterion_34b_whole_chunked_completes_without_total ... ok`; `criterion_34c_cut_chunked_never_completes_with_the_piece ... ok`; `criterion_34d_body_that_ends_by_closing_completes_with_a_warning ... ok` |
| 35 | redirecionador com dois espelhos | **passou** | `cargo test --workspace` | `criterion_35_segments_stay_on_the_probed_mirror_even_after_resuming ... ok`; `criterion_35_after_a_kill_asks_the_saved_mirror_directly ... ok` |
| 36 | servidor sem saída termina em erro | **passou** | `cargo test --workspace` | `criterion_36_server_that_cuts_and_does_not_resume_ends_in_error ... ok`; `criterion_36_server_that_lies_about_the_size_without_range_ends_in_error ... ok` |
| 37 | conexão muda | **passou** | `cargo test --workspace` | `criterion_37_mute_connection_is_abandoned ... ok`; `criterion_37_waiting_for_the_limit_does_not_count_as_silence ... ok` |
| 38 | morte durante a finalização | **passou** | `cargo test --workspace` | `criterion_38_kill_while_finishing_comes_back_completed ... ok`; `criterion_38_what_died_while_finishing_opens_completed_without_the_network ... ok` |
| 39 | pasta de dados ocupada | **passou** | `cargo test --workspace` e `fetchrush download` com a janela aberta | `criterion_39_with_the_lock_taken_every_command_exits_with_code_3 ... ok`; `criterion_39_without_an_api_on_the_other_side_add_list_and_remove_exit_with_code_3 ... ok`; `criterion_39_remove_uses_the_api_of_the_folder_holder ... ok`; `criterion_39_the_second_instance_neither_opens_nor_writes ... ok` |
| 40 | `Content-Encoding` não pedido | **passou** | `cargo test --workspace` | `criterion_40_compression_nobody_asked_for ... ok` |

## Regras do programa

Valem mais que o plano e não estão nos 40 critérios.

| Regra | Marca | O que foi visto |
|---|---|---|
| Página no Playwright em Chromium, Firefox e WebKit, a 320, 375, 768, 1024, 1440 e 1920 px, nos dois temas, com e sem movimento reduzido, no repositório | **passou** | `qa/site.spec.ts`, na execução 51907940311. Ver o critério 32 |
| A mesma suíte no CI | **passou** | `ci` 51907939162, em `ubuntu-latest` e `windows-latest`, e `page` 51907940311, os dois sobre `e842660` |
| Janela testada com o `appassert`, em vários tamanhos e nos dois temas | **não testado** | não há teste no repositório. O `appassert` pede a tela desbloqueada. As telas são cobertas pelo `egui_kittest`, em 760, 1100 e 1440 px, nos dois temas, e a janela real pelas imagens do `--print` |
| Código em inglês | **passou** | ver "Nomes em inglês" |
| Uma linguagem por projeto | **passou** | Rust; TypeScript só nos testes do Playwright; HTML, CSS e JavaScript só no que o navegador roda (`site/` e `extension/`). `git ls-files` não lista `.py`, `.sh`, `.swift` nem `.mjs` |

### Nomes em inglês

Rodado em 26/12/2026 sobre `65c1a85`, na raiz do repositório, antes da janela nova. Lê os arquivos de código versionados, tira comentários e textos entre aspas (e o texto corrido do HTML, os `name:` dos workflows e as expressões regulares dos testes, que citam mensagens) e mostra cada identificador com acento ou com um radical do código antigo. A última linha faz o mesmo com o nome de todos os arquivos.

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
| `node --test qa/shelf.test.ts` | 5 passaram, 0 falharam, na execução 51907940311 |

## Mídias

Todas em `site/media/` e carregadas pela página. Imagens e vídeo foram refeitos em 26/12/2026, na execução 51976129708; seis imagens, de novo, na 52001371876. O vídeo e as fotos da página inteira são de antes do último ajuste na barra. Nenhuma tela foi montada em editor de imagem.

| Arquivo | Como saiu |
|---|---|
| `window-dark.png`, `window-light.png` | cópias de `app-list-*-1100.png`, conferidas por `crates/app/tests/images.rs`: interface real, com lista de exemplo. A janela real, gravada por ela mesma (`fetchrush-app --print`) com downloads de verdade contra o `fetchrush-faults`, está em `docs/evidence/design/window-*.png`, em 1024 px, a tela do computador do GitHub |
| `fetchrush.mp4`, `fetchrush-poster.png` | `KITTEST_RECORD=1 cargo test -p fetchrush-app --features video --test walkthrough`: interface e motor reais, renderizada fora da tela, o que a legenda do vídeo diz. 4 quadros por segundo, H.264 |
| `screen-*-dark.png`, `screen-*-light.png` | cópias das imagens conferidas por `crates/app/tests/images.rs`: interface real, com lista de exemplo |

O vídeo foi visto, um quadro a cada 4 s. A Gravação de Tela não está liberada neste computador: não há vídeo da janela real.

## Testes de tempo no Windows

Sete testes caíam de vez em quando no `windows-latest`, e um deles também no `ubuntu-latest`. Um oitavo apareceu na medição. O motivo de cada conserto está em `docs/decisions.md`.

| Teste | Causa | De quem era |
|---|---|---|
| `rule_i1` e `rule_i5` | O andamento conta o que está no disco. Com o disco parado, a rede trazia o resto do arquivo, e ele acabava antes da pausa | do teste |
| `criterion_11` | Media com o relógio um tempo que incluía o disco do computador do GitHub | do teste, agravado pelo produto |
| `criterion_13_global` e `criterion_13_pausing` | O diário a cada 50 ms parava o escritor, e a velocidade medida era a do disco. No primeiro, a janela de 12 s ainda era curta para blocos de 408 KiB | do teste, agravado pelo produto |
| `criterion_24_ctrl_c_with_the_file_just_completed` | O processo às vezes saía antes de o Ctrl-C chegar | do teste |
| `busy_port_becomes_a_warning` | A janela anunciava a porta nova antes da resposta que fecha os Ajustes: um clique rápido em "Ajustes" se perdia | **do produto**, em todos os sistemas |
| `criterion_14_refusal_before_the_first_206` | Cada trecho que acaba espera o disco. Na rodada mais lenta medida isso foi 8,28 dos 8,78 s | do teste |

O agravante era um **defeito do produto no Windows**: o arquivo grande não nascia esparso, e o primeiro bloco do último trecho fazia o NTFS escrever zeros em tudo que vem antes. Em 1 GiB, escrever a 7/8 do arquivo levou 5,16 s mais 2,1 s de gravação; com o arquivo esparso, 95 µs mais 41 ms (execução [51998198565](https://github.com/edsuuu/fetchrush/actions/runs/51998198565)).

Falhas em três matrizes de 20 computadores `windows-latest`, com os binários de antes e de depois se revezando no mesmo computador: execuções [52001145099](https://github.com/edsuuu/fetchrush/actions/runs/52001145099), [52005751483](https://github.com/edsuuu/fetchrush/actions/runs/52005751483) e [52009738245](https://github.com/edsuuu/fetchrush/actions/runs/52009738245). "Normal" é o binário de teste inteiro, como no `ci`; as outras colunas têm outro programa ocupando o disco ou o processador.

| Teste | Normal, antes | Disco ocupado, antes | Processador ocupado, antes | Depois, em tudo |
|---|---|---|---|---|
| `rule_i1` | 0 de 120 | 15 de 120 | | 0 de 240 |
| `rule_i5` | 1 de 120 | 5 de 120 | | 0 de 240 |
| `criterion_11` | 1 de 120 | 11 de 120 | | 0 de 240 |
| `criterion_13_global` | 4 de 120 | 24 de 120 | | 0 de 240 |
| `criterion_13_pausing` | 3 de 120 | 4 de 120 | | 0 de 240 |
| `criterion_24` | 0 de 120 | 0 de 120 | 6 de 380 | 0 de 620 |
| `busy_port` | 36 de 720 | 0 de 280 | 15 de 380 | 1 de 1.380 |

- **A falha de `busy_port` depois do conserto** foi na primeira matriz: a porta solta ia para o servidor de outro teste. Com a porta 4750 foram 0 de 1.060. O conserto do `bridge.rs` só estava na terceira, com 0 de 500.
- **`criterion_13_global` ainda caiu 2 vezes em 300** em outra medição, a [52012679327](https://github.com/edsuuu/fetchrush/actions/runs/52012679327), já sem a espera do disco. Foi daí que saiu a média de 24 s.
- **`criterion_14` caiu 2 vezes em 120 antes, 1 em 80 depois** do conserto dos outros, e uma no `ci` [52010475066](https://github.com/edsuuu/fetchrush/actions/runs/52010475066).
- **No código final**, a suíte `network` inteira rodou 300 vezes no Windows sem nenhuma falha, na execução [52016505072](https://github.com/edsuuu/fetchrush/actions/runs/52016505072). O limite de 0,5 MiB/s ficou entre 0,465 e 0,517. Ela aparece vermelha por outro job: tirei também a regra que solta o trecho de uma conexão recusada, e `criterion_14_refusal_before_the_first_206` continuou passando, porque outra conexão assume o trecho do mesmo jeito.
- **O preço:** `criterion_13_global` leva 12 s a mais, e a suíte `network` passou de uns 33 para 43 s.
- **Cada teste cai quando a regra sai do produto.** Tirei uma regra por vez, com o teste passando antes: retomada do zero, sétima conexão como teto, limite global ignorado, mudança de limite ignorada, Ctrl-C que sai com 130 ou larga o lote, porta que não muda, porta anunciada antes da resposta, token à mostra, arquivo sem a marca de esparso, e quem espera o `Retry-After` sem ninguém assumir o trecho.

Não testado: disco rígido de verdade, `fsutil` numa conta sem administrador (só com `runas /trustlevel`, que tira o direito mas não troca a conta) e Windows fora do GitHub.

## Continuam abertos

1. **Falta o teste da janela com o `appassert`.**
2. **Ninguém abriu a janela no Windows nem no Linux.** Neles a prova é a dos testes automáticos.
3. **Leitor de tela não foi usado**, nem na janela nova nem na página.
4. **Fora da API, ainda há erro na língua do sistema.** Os avisos da janela que não falam de um download (lista que não abre ou não grava, pasta que não abre) e as mensagens do `fetchrush serve` sobre cada download saem com o texto técnico.
5. **`page_on_resume_or_midway_keeps_the_progress` pode ter a mesma fraqueza dos testes de tempo.** Ele também espera o andamento do disco com a rede solta. Não caiu em nenhuma rodada, e não foi mexido. Os oito que caíam estão em "Testes de tempo no Windows".
6. **`cargo run -p` compila de novo depois do `cargo build --release`.**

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

1. Ligar o Pages e o "Report a vulnerability".
2. Carregar a extensão no navegador dele.
3. VoiceOver e NVDA, e abrir a janela no Windows e no Linux.
4. Desbloquear a tela do Mac e liberar a Gravação de Tela para o terminal, para o teste com o `appassert`.
5. Baixar de um site real.
6. Assinar e notarizar os binários.
