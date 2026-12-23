# Puxa: arquitetura

Stack: Rust 1.97.1 (edição 2024), `reqwest` 0.13.5 sobre `tokio` 1.55.0, interface em `egui`/`eframe` 0.38.1, testes de tela com `egui_kittest` 0.38.1. Versões conferidas no crates.io em 23/12/2026 e travadas com `=` no `Cargo.toml` da raiz.

## Módulos

```
crates/motor     puxa-motor   biblioteca: tudo que baixa, guarda e agenda
  dominio/       puro, sem rede, disco, relógio nem tokio
    trechos      mapa de trechos, divisão dinâmica, foto para o diário
    validador    ETag e Last-Modified, leitura de Content-Range, decisão por resposta
    nome         nome de arquivo seguro, Content-Disposition, categoria pela extensão
    limite       balde de fichas (o instante entra como parâmetro)
    agenda       horário da fila -> ligar, desligar ou nada (a hora entra como parâmetro)
    estado       tipos: Download, Fila, Categoria, Ajustes, Estado, Erro
  sonda          primeiro pedido: descobre modo, tamanho, validador e nome
  trecho         uma conexão: pede o intervalo, confere a resposta, entrega blocos
  escritor       uma thread por download: escreve, avança posição, sincroniza, grava o diário
  diario         leitura e gravação atômica do diário de um download
  servico        filas, agenda, comandos, foto para quem exibe, estado.json, trava de instância
  api            API local em 127.0.0.1 com token
crates/falhas    puxa-falhas  servidor de falhas (biblioteca para os testes, binário para demonstração)
crates/cli       puxa         linha de comando
crates/app       puxa-app     janela (eframe): tema, componentes, telas
extensao/        extensão Manifest V3, sem build
site/            página estática, sem build
assets/          fontes e ícones com as licenças
```

Dependência aponta para dentro: `app`, `cli` e `api` conhecem `servico`; `servico` conhece `dominio`; `dominio` não conhece ninguém. A prova é um teste que falha se algum arquivo de `dominio/` importar `tokio`, `reqwest` ou `std::fs`.

Não há interface com uma implementação só. `Servico` é uma struct concreta: o app, a CLI e a API usam a mesma.

## Fluxo de um download

1. **Entrada.** `Servico::adicionar(url, pasta, fila, tamanho_esperado)` valida a URL (só `http` e `https`, sem credencial, até 8 KiB) e grava o download em `estado.json` como "na fila".
2. **Sonda.** `GET` com `Range: bytes=0-0` e `Accept-Encoding: identity`.
   - 206 com `Content-Range: bytes 0-0/N` e validador forte (ETag sem `W/`, ou `Last-Modified` quando não há ETag): modo **trechos**, total `N`.
   - 200: o servidor ignora `Range`. Modo **fluxo único**, e o corpo desta mesma resposta já é o arquivo.
   - 206 sem validador forte: modo fluxo único, com novo `GET` sem `Range`.
   - `Content-Encoding` diferente de `identity`, tamanho diferente do `tamanho_esperado`, 4xx e 5xx: erro.
   O nome sai do `Content-Disposition` ou do fim da URL e passa por `dominio::nome`. A categoria sai da extensão e define a pasta quando o usuário não escolheu outra.
3. **Arquivo parcial.** `pasta/nome.ext.puxa`, criado com `create_new` e tamanho `N` (esparso). O nome é reservado procurando um livre entre `nome.ext` e `nome (1).ext`, olhando também os `.puxa`.
4. **Trechos.** O mapa começa com `min(conexões, N / 1 MiB)` trechos iguais. Cada conexão pede `Range: bytes=a-b` com `If-Range: <validador>` e confere a resposta antes de aceitar um byte:
   - 200: o arquivo mudou. Recomeço.
   - 206 com ETag ou `Last-Modified` diferente do guardado, ou total diferente: mudou. Recomeço.
   - 206 com início diferente do pedido: erro, nada é escrito.
   - blocos além do fim do trecho são descartados.
   Quando uma conexão termina, `trechos::proximo` entrega um trecho parado ou a metade final do maior trecho ativo (se sobrarem 2 MiB ou mais). O dono do trecho dividido vê o fim menor e para ali.
5. **Escritor.** As conexões mandam `(posição, bloco)` por canal limitado (64 blocos) para a thread do download. Ela escreve com escrita posicional e só então avança a posição do trecho. A cada 1 s, e em pausa, erro ou fim de trecho: tira a foto do mapa, chama `sync_data` e grava o diário (`tmp`, `fsync`, `rename`).
6. **Fim.** Mapa completo e sem buraco, tamanho do arquivo igual a `N`: `sync_all`, confere de novo que o nome final está livre, renomeia `.puxa` para o nome final, apaga o diário e marca "concluído".
7. **Retomada.** Lê o diário, refaz a sonda. Validador e total iguais e `.puxa` com tamanho `N`: continua das posições do diário. Qualquer diferença, diário ilegível ou `.puxa` ausente: recomeça do zero.
8. **Recomeço por mudança.** Para todas as conexões, apaga `.puxa` e diário, registra "o arquivo mudou no servidor" e volta ao passo 2. Depois de 3 recomeços seguidos: erro.

### As regras que impedem arquivo corrompido

| # | Regra |
|---|---|
| I1 | O diário nunca diz mais do que o disco tem: a posição só avança depois da escrita, e o diário só é gravado depois do `sync_data` da foto que ele descreve. |
| I2 | Trecho só existe com validador forte. Todo pedido leva `If-Range`. |
| I3 | Toda resposta 206 é conferida (início, total, validador) antes do primeiro byte. Nunca se escreve além do fim do trecho. |
| I4 | O nome final só aparece por `rename`, com mapa completo e arquivo sincronizado. |
| I5 | Arquivo que mudou não é remendado: tudo é descartado. |
| I6 | Uma instância por pasta de dados (`File::try_lock` em `trava`). Duas instâncias nunca escrevem o mesmo `.puxa`. |
| I7 | Os trechos sempre cobrem `[0, N)` sem buraco nem sobreposição. Teste de propriedade com 10.000 sequências sorteadas de dividir, avançar e terminar. |

Diário mais velho que o disco é seguro: ele afirma menos, e os bytes repetidos são regravados com o mesmo conteúdo, garantido pelo `If-Range`.

## Serviço

- Um runtime `tokio` de 2 threads, criado por `Servico::abrir(pasta_de_dados)`.
- Comandos por canal: adicionar, pausar, retomar, remover, mover de fila, ligar e desligar fila, mudar ajustes.
- Quem exibe lê `servico.foto()`: cópia da lista com progresso, velocidade, tempo restante e posições dos trechos. O app pede novo quadro a cada 100 ms enquanto houver download ativo; a CLI lê a cada 250 ms. Sem barramento de eventos.
- Fila: nome, simultâneos (1 a 8), ligada ou desligada, agenda opcional (início, parada, todo dia ou uma vez). Fila "Principal" ligada, com 3 simultâneos. O agendador confere a cada 20 s com `agenda::acao(agenda, ultimo, agora)`.
- Limite de velocidade: um balde global e um opcional por download. A conexão espera fichas antes de entregar o bloco ao escritor.
- Tentativas: espera de 0,5 s a 30 s, dobrando; 8 falhas seguidas sem receber byte levam a "erro", com o diário mantido. `Retry-After` é respeitado até 60 s. 429 ou 503 em conexão extra reduz as conexões daquele download.

### Pasta de dados

`PUXA_DIR`, ou a pasta padrão do sistema (crate `directories`). Os testes sempre definem `PUXA_DIR` numa pasta temporária.

| Arquivo | Conteúdo |
|---|---|
| `estado.json` | downloads, filas, categorias, ajustes, versão do formato. Gravado com `tmp`, `fsync`, `rename`; o anterior fica em `estado.json.bak` |
| `diarios/<id>.json` | validador, total e trechos `(início, posição, fim)` de um download em andamento |
| `api.token` | token da API, permissão 0600 |
| `trava` | trava de instância |

## API local e extensão

- `hyper` 1.13 direto, escutando só em `127.0.0.1`, porta padrão 4260.
- `GET /v1/ping`, `GET /v1/downloads`, `POST /v1/downloads {url, pasta?, fila?, tamanho?}`.
- Toda rota exige `Authorization: Bearer <token>` (comparação em tempo constante), `Host` igual a `127.0.0.1:<porta>` ou `localhost:<porta>`, e `Origin` ausente ou de extensão (`chrome-extension://`). Corpo até 64 KiB. Sem cabeçalho CORS.
- A CLI usa a mesma API quando outra instância segura a trava (`adicionar` e `lista`).
- Extensão: `manifest.json` (permissões `downloads`, `contextMenus`, `storage`; host `http://127.0.0.1/*`), `fundo.js` (service worker), `opcoes.html` e `opcoes.js` (porta, token, "assumir downloads", botão de teste). Sem script de conteúdo e sem código remoto. Só cancela o download do navegador depois do 2xx da API.

## Linha de comando

```
puxa baixar <URL>... [-o PASTA] [--conexoes N] [--limite 500k] [--ca arquivo.pem] [--json]
puxa adicionar <URL>... [--fila NOME] [-o PASTA]
puxa lista [--json]
puxa remover <ID> [--apagar-parcial]
puxa servir [--porta 4260] [--ate-concluir]
```

`baixar` roda em primeiro plano e termina quando acaba. `servir` é o serviço sem janela: filas, agenda e API.

## Decisões

| Decisão | Alternativas | Escolha e motivo |
|---|---|---|
| Interface | `iced` 0.14 (sem AccessKit no upstream, só em forks); `slint` 1.19 (GPL-3.0 ou licença própria: atrito com Apache-2.0); `gpui` 0.3 (acessibilidade recente, sem ferramenta de teste de tela); webview com Tauri | **`egui`/`eframe` 0.38.1**, MIT ou Apache-2.0. AccessKit ligado por padrão; `egui_kittest` consulta a árvore de acessibilidade, reprova controle sem nome, tira print e grava vídeo sem abrir janela. O protótipo abaixo mostrou fonte própria, tokens e desenho livre do mapa de trechos. Webview descartado: não foi preciso. O `correnteza` chegou à mesma biblioteca e versão no protótipo dele (`../correnteza/docs/prototipos/README.md`) |
| Motor HTTP | `hyper` direto (mais código para redirecionamento, proxy e TLS); `curl` (dependência em C) | **`reqwest` 0.13.5**: expõe status, cabeçalhos e corpo em blocos, e devolve erro quando o corpo vem menor que o anunciado (provado no protótipo). Sem `gzip`, `brotli`, `cookies` nem `http2` |
| Versão do HTTP | HTTP/2 multiplexado numa conexão | **HTTP/1.1 apenas** (`http1_only`): cada trecho é uma conexão de verdade, que é de onde vem o ganho, e o servidor de falhas fica simples |
| TLS | `native-tls` (OpenSSL no Linux) | **`rustls` com verificador da plataforma**, padrão do `reqwest`. Fica atrás da feature `tls` (ligada por padrão) para o `cargo check` de Windows rodar neste Mac sem compilador C de Windows |
| Sonda | `HEAD` (muitos servidores respondem diferente do `GET`) | **`GET` com `Range: bytes=0-0`**: a resposta já diz se há `Range`, o total e o validador; se vier 200, o corpo é aproveitado |
| Validador | Aceitar ETag fraco; trechos sem validador | **Só validador forte.** Sem ele, uma conexão e sem retomada. Perde velocidade em poucos servidores e não corre risco de misturar versões |
| Escrita | `tokio::fs`; `spawn_blocking` por bloco | **Uma thread escritora por download**: uma só ordem de escrever, avançar, sincronizar e gravar o diário, que é a regra I1 |
| Persistência | SQLite (`rusqlite`, C embutido); `redb` | **Arquivos JSON com gravação atômica.** O estado muda por ação do usuário, não por byte baixado. Teto: regravar tudo fica caro perto de 50 mil itens; aí migra para SQLite |
| Onde fica o diário | Ao lado do `.puxa` | **Na pasta de dados**, um arquivo por download: a pasta do usuário recebe um arquivo só |
| Navegador | Native Messaging (exige gravar manifesto no perfil do navegador) | **HTTP em `127.0.0.1` com token**: nada é gravado no navegador e a CLI reaproveita |
| Token da API | Chaveiro do sistema | **Arquivo 0600.** Ele protege contra páginas web, que não leem arquivo; contra processo local do mesmo usuário nem o chaveiro protege. Senha de site, quando existir, vai para o chaveiro |
| CLI com o app aberto | Daemon separado | **A CLI abre o serviço no próprio processo;** se a trava está ocupada, fala com a API |
| Servidor de teste | Python; `wiremock` (não mente `Content-Length` nem corta no meio) | **`puxa-falhas`**, HTTP/1.1 escrito sobre `tokio::net`, com contadores para os testes afirmarem o que o servidor viu. TLS com `rcgen` e `tokio-rustls` só nos testes |
| Ícones | Crate `egui-phosphor` (atrasada em relação ao egui) | **Fonte Phosphor 2.1.2 (MIT) embutida**, com os códigos usados numa lista só |
| Seletor de pasta | Só campo de texto | **Campo de texto e botão com `rfd` 0.18**: o campo atende teclado e teste, o botão abre o diálogo do sistema |

## Segurança

- **Caminho.** O nome vindo de cabeçalho ou URL é reduzido a um único componente: sem `/`, `\`, `..`, caracteres de controle, nomes reservados do Windows, ponto ou espaço no fim; até 200 bytes; vazio vira `download`. O destino é sempre `pasta.join(nome)` e o teste confere que o pai é a pasta escolhida. O `.puxa` nasce com `create_new`, que não segue link pré-existente.
- **Limites do que vem da rede.** URL até 8 KiB, 10 redirecionamentos, nome até 200 bytes, corpo da API até 64 KiB, lote até 1.000 linhas. Cabeçalhos ficam nos limites do `hyper`.
- **Rede.** Só `http` e `https`. Credencial na URL recusada. Redirecionamento de `https` para `http` recusado. Certificado sempre verificado; `--ca` acrescenta uma autoridade, não existe modo inseguro. Sem cookies.
- **API.** Só `127.0.0.1`, token, `Host` e `Origin` conferidos: página web não consegue chamar, nem com DNS rebinding.
- **Segredos.** A v1 não guarda senha. O token fica fora do repositório e dos registros.
- **Fora sempre.** DRM, contorno de proteção de site, telemetria.
- **IDM.** Nada do executável, dos textos, dos ícones ou das telas dele. Só o que a ajuda pública descreve e o que o HTTP (RFC 9110) define.

## Falhas

| Falha | Comportamento |
|---|---|
| Conexão cortada, tempo esgotado, 5xx | Tenta de novo a partir da posição escrita; 8 falhas sem byte levam a "erro", retomável |
| Arquivo mudou no servidor | Recomeço do zero, com aviso; 3 seguidos levam a "erro" |
| Servidor entrega menos que o anunciado | "Erro: o servidor entregou menos do que anunciou"; o nome final não aparece |
| Disco cheio ou sem permissão | "Erro" com o motivo do sistema; o diário fica coerente e a retomada funciona depois |
| Processo morto | Diário e `.puxa` coerentes pela regra I1; retoma |
| Falta de energia | Coberta pela ordem `sync_data` antes do diário. Não testada: só SIGKILL é testado |
| Diário ilegível ou `.puxa` apagado | Recomeça do zero |
| `estado.json` ilegível | Carrega o `.bak`; se também falhar, guarda o arquivo como `estado.json.corrompido` e abre vazio. Nunca apaga |
| Segunda instância | A CLI usa a API; o app mostra "o Puxa já está aberto" e sai |
| Porta da API ocupada | O app segue sem API e mostra o aviso em Ajustes |

## Direção visual

Laranja e preto neutro, com tema claro. A ideia que só serve a este projeto: **o arquivo é uma barra preta cortada em trechos que enchem de laranja ao mesmo tempo.** Essa barra é o progresso na lista, a peça principal do painel de detalhe e a primeira dobra do site. Ela é preta com laranja nos dois temas.

Movimento com função: quando um trecho é dividido, o corte aparece no ponto da divisão e o trecho novo começa a encher dali. Mostra causa e efeito. Com "Reduzir movimento" ligado em Ajustes, o corte aparece sem transição (o egui não lê a preferência do sistema; o site usa `prefers-reduced-motion`).

Composição do app: barra de ações no topo; lateral com estados, categorias e filas; tabela densa no centro (linha de 28 px); painel de detalhe embaixo com o mapa grande e uma linha por conexão; rodapé com velocidade total, ativos, limite e estado da API. Cantos de 4 px, borda de 1 px, sem sombra.

### Tokens

| Token | Escuro (padrão) | Claro |
|---|---|---|
| `fundo` | `#0E0E0E` | `#FAFAFA` |
| `superficie` | `#171717` | `#FFFFFF` |
| `superficie-2` | `#1F1F1F` | `#F0F0F0` |
| `borda` | `#2E2E2E` | `#DADADA` |
| `texto` | `#F2F2F2` | `#141414` |
| `texto-2` | `#A8A8A8` | `#5C5C5C` |
| `laranja` (preenchimento, com texto `#0E0E0E`) | `#FF6A00` | `#FF6A00` |
| `laranja-texto` (link, foco, número em destaque) | `#FF6A00` | `#B84700` |
| `trilho` (fundo do mapa de trechos) | `#2A2A2A` | `#141414` |
| `ok` | `#4CC38A` | `#18794E` |
| `erro` | `#FF6B5E` | `#C62A1F` |

Os valores finais e o contraste são de quem implementa: um teste calcula a razão de contraste de cada par texto e fundo e falha abaixo de 4,5:1 (3:1 para o mapa e o anel de foco).

- **Título:** Big Shoulders Display 700 e 800 (OFL-1.1), em caixa alta, no nome do arquivo do painel de detalhe, nos títulos de diálogo e no site.
- **Texto:** IBM Plex Sans 400 e 600 (OFL-1.1). **Números, URL e tamanhos:** IBM Plex Mono 400 e 500 (OFL-1.1), para as colunas não dançarem.
- O egui lê TTF e OTF, não WOFF2: o app embute os TTF dos repositórios dos autores, com tag, SHA-256 e licença em `assets/fontes/`. O site usa os WOFF2 de `@fontsource/big-shoulders-display` 5.3.1, `@ibm/plex-sans` 2.0.0 e `@ibm/plex-mono` 2.5.0, copiados para `site/fontes/`.
- Tamanhos no app: 12 legenda, 13 corpo e tabela, 15 ênfase, 22 título. Espaços: 4, 8, 12, 16, 24.
- Ícones: Phosphor, um conjunto só. Botão só com ícone tem nome acessível.
- Estado nunca depende só de cor: ícone e texto acompanham.

### Telas e estados

Lista (vazia com instrução de colar um endereço, com dados, com 5.000 itens, com nome longo cortado no meio e completo na dica), detalhe (conectando, baixando, pausado, erro com motivo e "Tentar de novo", concluído com "Abrir pasta", "não retoma"), Adicionar (um endereço ou lote, pasta, fila, começar agora ou deixar na fila), Filas e agenda, Categorias, Ajustes (conexões, limite, pasta padrão, tema, reduzir movimento, extensão com porta, token e botão de copiar).

Teclado: Cmd/Ctrl+N adiciona, Espaço pausa e retoma, Delete remove, setas andam na lista, Cmd/Ctrl+vírgula abre Ajustes, Tab percorre tudo.

## Como a tela é provada

- `egui_kittest`: roda a interface real sem janela, acha controles pelo nome acessível, reprova controle sem nome, compara imagem e grava MP4 (feature `video`, com o `ffmpeg` já instalado).
- Comparação de imagem só no macOS, onde as referências são geradas. Em Linux e Windows os mesmos testes rodam sem comparar imagem.
- `puxa-app --print arquivo.png` usa `ViewportCommand::Screenshot` para a janela real fotografar a si mesma e sair. A gravação de tela está negada neste Mac (conferido por outro time em 22/12/2026); este caminho não precisa dela e não captura a tela do dono.
- Site: `qa/capturar.mjs` com `playwright-core` 1.66.1 e `channel: "chrome"`, sem janela e sem baixar navegador, em 375, 768 e 1440 px.
- Leitor de tela de verdade (VoiceOver, NVDA) depende do dono: ligar o VoiceOver muda ajuste do macOS.

## Protótipos executados em 23/12/2026

Descartáveis, em pasta temporária, fora do repositório.

| O que | Comando | Resultado |
|---|---|---|
| Trechos, diário e `If-Range` com `reqwest` 0.13.5 contra servidor de falhas em `127.0.0.1:4260`, arquivo de 8 MiB, 4 trechos | `proto URL destino` e `shasum -a 256` | SHA igual em: normal; corte a cada 300 KiB; servidor sem `Range` (fluxo único); ETag trocado com `If-Range` honrado (1 recomeço); ETag trocado com `If-Range` ignorado (1 recomeço). Servidor que anuncia 1.000 bytes a mais: erro, sem arquivo final |
| SIGKILL | `kill -9` aos 1,2 s, depois retomada; e 3 mortes seguidas | Diário com as 4 posições no disco; retomou e SHA igual nos dois casos |
| Tela com `egui` 0.38.1 e `egui_kittest` | `cargo test --test tela` | Fonte de título carregada de arquivo, mapa de trechos desenhado à mão com papel `ProgressIndicator` e nome "4 trechos, 59% baixado", clique em "Pausar" achado pelo nome, PNG gerado sem abrir janela |
| Windows | `cargo check --tests --target x86_64-pc-windows-msvc` com `eframe`, `rfd` e `egui_kittest` | Passou. O mesmo comando no protótipo do motor falhou só no código que usava `std::os::unix`: a checagem pega esse tipo de erro |
| TLS | `cargo run` com `reqwest` e feature `rustls` | Compilou neste Mac (aws-lc-rs 1.20.0) e falhou limpo ao conectar numa porta fechada |

O que os protótipos ensinaram:

- O primeiro teste de troca de ETag passou sem testar nada: todas as conexões abriram antes da troca. O teste precisa combinar troca com corte e afirmar, pelo contador do servidor, que houve pedido depois da troca.
- O `egui` sem a feature `default_fonts` não tem fonte nenhuma: o app precisa registrar a fonte de texto antes do primeiro quadro.
- Sem referência, o teste de imagem falha na primeira execução: gerar com `UPDATE_SNAPSHOTS=true`.
