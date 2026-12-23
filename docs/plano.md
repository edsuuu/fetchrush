# Puxa: plano

Nove tarefas. A T1 entrega o fio inteiro (endereço, trechos, disco, retomada, CLI) e já ataca o maior risco. Rodam no máximo duas ao mesmo tempo, na mesma pasta: T4, T5 e T6 podem coincidir e não tocam nos mesmos arquivos.

## Vale para todas

- Comandos a partir da raiz do projeto. Compilação e suíte: `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 <comando>`. Janela: `python3 ../programa/bin/vez tela 1 <comando>`.
- Portas: 4260 é a padrão da API do produto e da demonstração manual. Os testes pegam a primeira livre entre 4261 e 4269 com `puxa_falhas::escutar_na_faixa` (tenta `bind` em ordem e espera se todas estiverem ocupadas). Um servidor por binário de teste, com uma rota por teste. Nunca porta 0.
- Todo teste e todo script define `PUXA_DIR` e a pasta de destino dentro de `mktemp -d /private/tmp/puxa-XXXXXX` (nos testes Rust, pasta temporária própria) e apaga no fim. Nada toca a pasta de downloads nem a pasta de dados real.
- Todo processo iniciado (servidor, `puxa servir`, app) é encerrado pelo PID, com `trap` ou `Drop`, também quando o teste falha.
- Nenhum arquivo, saída gravada, print ou mensagem de commit com caminho absoluto da máquina ou nome do dono. Nomes de exemplo só de conteúdo livre (`ubuntu-26.04-desktop-arm64.iso`, `blender-5.0-linux-x64.tar.xz`, `big-buck-bunny-1080p.mp4`), com bytes gerados.
- A T1 trava todas as dependências do workspace em `[workspace.dependencies]` e gera o `Cargo.lock`. Depois dela, quem precisar de dependência nova registra em `docs/decisoes.md` e é a única tarefa em andamento a mexer no `Cargo.lock`.
- Só `127.0.0.1`. Baixar de site real depende do dono.

## T1. Fio de ponta a ponta: baixar em trechos e retomar pela CLI

- **Papel:** dev-back. **Modelo:** opus. **Effort:** high. **Depende de:** nada.
- **Arquivos:** `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.gitignore`, `crates/falhas/**`, `crates/motor/Cargo.toml`, `crates/motor/src/{lib,sonda,trecho,escritor,diario}.rs`, `crates/motor/src/dominio/{mod,trechos,validador,estado}.rs`, `crates/motor/tests/integridade.rs`, `crates/cli/**` (só `baixar`), `crates/cli/tests/matar.rs`, `crates/app/{Cargo.toml,src/main.rs}` (janela vazia, só para travar as dependências). A feature `tls` já nasce declarada em `motor`, `cli` e `app`.
- **Resultado:** `puxa baixar <URL> -o <pasta>` baixa em trechos fixos, retoma e obedece às regras I1 a I5 e I7 de `docs/arquitetura.md`. `puxa-falhas` com todos os modos: corta depois de N bytes, ignora `Range`, troca de versão depois de N bytes (honrando ou não `If-Range`), anuncia a mais, `Content-Range` errado, entrega a mais, sem validador, ETag fraco, só `Last-Modified`, taxa por conexão, teto de conexões, e contadores (pedidos, intervalos, conexões simultâneas, pedidos depois da troca). Critérios 1 a 10; o 7 com 5 mortes.
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-falhas -p puxa-motor -p puxa-cli` passa, com um teste por critério de 1 a 10 comparando SHA-256, e `cargo check -p puxa-app` compila.

## T2. Motor: divisão dinâmica, limite de velocidade, nomes seguros, categorias e HTTPS

- **Papel:** dev-back. **Modelo:** opus. **Effort:** high. **Depende de:** T1.
- **Arquivos:** `crates/motor/src/dominio/{trechos,limite,nome}.rs`, `crates/motor/src/{sonda,trecho}.rs`, `crates/motor/tests/rede.rs`, `crates/falhas/src/tls.rs`, opções `--conexoes`, `--limite` e `--ca` em `crates/cli/src/main.rs`.
- **Resultado:** divisão dinâmica com trecho mínimo de 1 MiB; teto de conexões e redução com 429 ou 503; balde de fichas global e por download, trocado ao vivo; nome seguro e categoria pela extensão; HTTPS com `--ca`; recusa de esquema, credencial na URL e redirecionamento de `https` para `http`; conferência do `tamanho_esperado` na sonda; feature `tls`; teste que proíbe `tokio`, `reqwest` e `std::fs` em `dominio/`. Critérios 11 a 14, 17 (nomes), 27, 28, 29 (no motor) e a regra I7 com 10.000 sequências.
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-motor` passa (inclui `rede` e os testes de `dominio`) e `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo check -p puxa-motor --no-default-features --target x86_64-pc-windows-msvc` passa.

## T3. Serviço: estado persistente, filas, agenda, trava e CLI completa

- **Papel:** dev-back. **Modelo:** sonnet. **Effort:** high. **Depende de:** T2.
- **Arquivos:** `crates/motor/src/servico.rs`, `crates/motor/src/dominio/{agenda,estado}.rs`, `crates/motor/tests/servico.rs`, `crates/cli/src/*.rs`, `crates/cli/tests/cli.rs`.
- **Resultado:** `Servico` com comandos e `foto()`; `estado.json` atômico com `.bak` e tratamento de arquivo ilegível; filas com simultâneos, ligar e desligar; agenda diária ou única; categorias com pasta; trava de instância; CLI `baixar`, `adicionar`, `lista --json`, `remover`, `servir --ate-concluir`, com `--json` em linhas no `baixar` (progresso e trechos), Ctrl-C pausando limpo e código de saída. Critérios 15 a 18 e 24 (sem a parte da API).
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-motor --test servico` e `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-cli --test cli` passam.

## T4. Teste de caos e medições

- **Papel:** tester. **Modelo:** sonnet. **Effort:** high. **Depende de:** T3.
- **Arquivos:** `crates/motor/tests/caos.rs`, `crates/motor/tests/propriedades.rs`, `crates/cli/tests/matar.rs`, `bin/medir.sh`, `docs/evidencias/medicoes.json`, `docs/evidencias/traco.json`. Correção de bug achado: só em `crates/motor/src/{sonda,trecho,escritor,diario}.rs` e `dominio/trechos.rs`.
- **Resultado:** 30 sementes combinando corte, troca de versão, taxa e teto de conexões, sempre com SHA igual ou erro limpo; 20 mortes sorteadas com retomada (critério 7 inteiro); morte durante a gravação do `estado.json`; para cada regra I1 a I7, o registro de que o teste falha quando a regra é removida; medição de 1 contra 8 conexões e o traço de um download real para o site. Suíte rápida em cerca de 1 minuto; o lento fica `#[ignore]`.
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-motor --test caos --test propriedades -- --include-ignored`, `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-cli --test matar -- --include-ignored` e `sh bin/medir.sh` passam; o último grava `docs/evidencias/medicoes.json` e falha se 8 conexões não forem pelo menos 4 vezes mais rápidas que 1.

## T5. App: tema, componentes e fluxo principal

- **Papel:** dev-front. **Modelo:** opus. **Effort:** medium. **Depende de:** T3.
- **Arquivos:** `crates/app/**`, `assets/fontes/**`, `assets/icones/**`, `bin/print-janela.sh`, `docs/evidencias/design/app-*.png`.
- **Resultado:** tokens com teste de contraste; Big Shoulders Display, IBM Plex Sans e IBM Plex Mono em TTF, com origem, SHA-256 e licença (se o TTF variável não der o peso certo no egui, usar a instância estática); ícones Phosphor; janela com barra de ações, lateral, tabela ordenável e virtualizada, mapa de trechos na lista e no detalhe com a animação de corte, rodapé; Adicionar (um endereço), pausar, retomar, pausar tudo, remover, abrir pasta; estados vazio, conectando, baixando, pausado, erro, concluído, nome de 200 caracteres e 5.000 itens; teclado e foco visível; temas escuro e claro; `puxa-app --print`. Critérios 20, 22 e 23, e o 21 para as ações desta tarefa.
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-app` passa (contraste, nomes acessíveis, comportamento contra `puxa-falhas`, imagens em 760, 1100 e 1440 px nos dois temas) e `python3 ../programa/bin/vez tela 1 sh bin/print-janela.sh` grava `docs/evidencias/design/app-janela-real.png` e não deixa processo aberto. Quem entrega e quem revisa abrem as imagens.

## T6. API local e extensão de navegador

- **Papel:** dev-back. **Modelo:** sonnet. **Effort:** high. **Depende de:** T3.
- **Arquivos:** `crates/motor/src/api.rs`, uma linha em `crates/motor/src/lib.rs`, `crates/motor/tests/api.rs`, `crates/cli/src/{main,servir}.rs` (API no `servir`; `adicionar` e `lista` pela API quando a trava está ocupada), `crates/cli/tests/api_cli.rs`, `extensao/**`.
- **Resultado:** API em `127.0.0.1` com token, `Host`, `Origin` e teto de corpo; token em arquivo 0600; extensão Manifest V3 com menu de contexto, "assumir downloads" que só cancela depois do 2xx, página de opções com teste de conexão, ícones PNG commitados; `extensao/LEIA-ME.md` com o passo a passo de carregar à mão. Critérios 25, 26 e 24 (parte da API).
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-motor --test api`, `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-cli --test api_cli` e `node --test extensao/testes/` passam; o teste em Node sobe `puxa servir` e `puxa-falhas` em portas da faixa, usa um `chrome` simulado contra a API real e encerra os dois.

## T7. App completo: filas, agenda, categorias, ajustes e lote

- **Papel:** dev-front. **Modelo:** sonnet. **Effort:** high. **Depende de:** T5, T6.
- **Arquivos:** `crates/app/src/telas/{adicionar,filas,categorias,ajustes}.rs`, `crates/app/src/main.rs`, `crates/app/tests/**` (inclui `roteiro.rs`), `crates/app/Cargo.toml` (feature `video`), `docs/evidencias/design/app-*.png`.
- **Resultado:** Filas e agenda, Categorias, Ajustes (conexões, limite, pasta padrão, tema, reduzir movimento, extensão com porta, token e copiar), lote colado com linha inválida apontada, aviso de segunda instância e de porta ocupada; `roteiro.rs` percorre adicionar, dividir, pausar, matar a conexão, retomar e concluir contra `puxa-falhas`, e grava MP4 com `KITTEST_RECORD=1`. Critérios 19 e 21 inteiros; 15, 16 e 17 pela tela.
- **Prova:** `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test --workspace` passa, `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo clippy --workspace --all-targets -- -D warnings` não acusa nada, e `KITTEST_RECORD=1 CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo test -p puxa-app --features video --test roteiro` gera um MP4 que abre.

## T8. Site, README, licença, comunidade e CI

- **Papel:** dev-front. **Modelo:** sonnet. **Effort:** high. **Depende de:** T4, T7.
- **Arquivos:** `site/**`, `qa/{package.json,package-lock.json,capturar.mjs}`, `README.md`, `README.en.md`, `LICENSE`, `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `.github/ISSUE_TEMPLATE/**`, `.github/PULL_REQUEST_TEMPLATE.md`, `.github/workflows/{ci,pages}.yml`, `docs/primeiras-tarefas.md`, `docs/evidencias/design/site-*.png`.
- **Resultado:** página sem build cuja primeira dobra é o mapa de trechos reproduzindo `docs/evidencias/traco.json` (copiado para `site/dados/`), com os números de `medicoes.json` e a condição da medida escrita; print real do app; título em Big Shoulders Display com WOFF2 e licença em `site/fontes/`; `prefers-reduced-motion` e conteúdo legível sem JavaScript; link curto para os limites conhecidos. README em português com instalação, primeiro download pelo servidor de exemplo e limites; versão curta em inglês. Apache-2.0 e `NOTICE` com fontes e ícones. CI em macOS, Linux e Windows: `fmt`, `clippy`, `test`, `build --release`, artefatos (`puxa.exe` e `puxa-app.exe` no Windows), teste da extensão; `AWS_LC_SYS_PREBUILT_NASM=1` no Windows. `pages.yml` com `upload-pages-artifact` e `deploy-pages` em jobs separados. Critérios 30 a 33.
- **Prova:** `ruby -ryaml -e 'ARGV.each { |f| YAML.load_file(f) }' .github/workflows/*.yml`, `cargo fmt --check`, `CARGO_BUILD_JOBS=2 python3 ../programa/bin/vez pesado 3 cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` e `python3 ../programa/bin/vez tela 1 node qa/capturar.mjs` passam; o último serve `site/` em uma porta da faixa, abre no Chrome instalado sem janela em 375, 768 e 1440 px, falha se houver rolagem horizontal e grava `docs/evidencias/design/site-*.png`. O CI em si só roda depois da publicação.

## T9. QA: validação, prints e vídeo reais

- **Papel:** qa. **Modelo:** sonnet. **Effort:** high. **Depende de:** T8.
- **Arquivos:** `docs/validacao.md`, `site/midia/**`, `docs/evidencias/**`.
- **Resultado:** README seguido do zero numa pasta temporária; cada critério de `docs/objetivo.md` marcado como passou, falhou ou não testado, com comando e saída; prints da janela real (`--print`) e das telas nos dois temas; vídeo do `roteiro` gravado da interface real contra o motor real, com a legenda dizendo que foi renderizado fora da tela; mídias em `site/midia/` e conferidas na página; busca por caminho absoluto e nome do dono em arquivos e histórico; processos e temporários conferidos com `../programa/bin/faxina`. Bug vira relato com passos, esperado e obtido.
- **Prova:** `test -s site/midia/puxa.mp4 && ls site/midia/*.png && grep -c -E "passou|falhou|não testado" docs/validacao.md && ! git grep -nIE "/U[s]ers/"` passa, e `python3 ../programa/bin/vez tela 1 node qa/capturar.mjs` mostra as mídias carregadas na página.

## Bloqueios que dependem do dono

1. Publicar em `edsuuu/puxa`, ligar o GitHub Pages e rodar o CI. Até lá, "compila e testa no Windows e no Linux" e os artefatos `.exe` ficam como não testados; aqui só o `cargo check` para Windows.
2. Extensão em navegador de verdade: o Chrome instalado não aceita mais `--load-extension`, e o perfil do dono não pode ser tocado. Ou o dono autoriza baixar o Chrome for Testing (cerca de 170 MB) para uma pasta temporária, ou carrega `extensao/` à mão seguindo `extensao/LEIA-ME.md`.
3. Leitor de tela real (VoiceOver no macOS, NVDA no Windows) e abrir a interface no Windows.
4. Baixar de um site real, fora de `127.0.0.1`.
5. Assinatura e notarização dos binários para macOS e Windows.
6. Vídeo da janela real: a gravação de tela está negada neste Mac. O vídeo da v1 sai da interface real renderizada fora da tela.
