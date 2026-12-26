# Fetchrush: arquitetura

Stack: Rust 1.97.1 (edição 2024), `reqwest` 0.13.5 sobre `tokio` 1.55.0, interface em `egui`/`eframe` 0.38.1, testes de tela com `egui_kittest` 0.38.1. Versões conferidas no crates.io em 23/12/2026 e travadas com `=` no `Cargo.toml` da raiz.

## Módulos

```
crates/engine    fetchrush-engine  biblioteca: tudo que baixa, guarda e agenda
  domain/        puro, sem rede, disco, relógio nem tokio
    segments     mapa de trechos, divisão dinâmica, foto para o diário
    validator    ETag e Last-Modified (forte ou não), leitura de Content-Range, decisão por resposta
    name         nome de arquivo seguro, Content-Disposition, categoria pela extensão
    limit        balde de fichas (o instante entra como parâmetro)
    schedule     horário da fila -> ligar, desligar ou nada (a hora entra como parâmetro)
    state        tipos: Download, Queue, Category, Settings, State, Error
  download       um download do começo ao fim: sonda, trechos ou fluxo único, recomeço, retomada e pausa
  probe          primeiro pedido: descobre URL final, modo, tamanho, validador e nome
  segment        uma conexão: pede o intervalo (ou o arquivo todo), confere a resposta, entrega blocos
  limit          o balde de fichas com relógio e espera, dividido entre conexões e downloads
  writer         uma thread por download: escreve, avança posição, sincroniza, grava o diário
  journal        leitura e gravação atômica do diário de um download
  service        filas, agenda, comandos, foto para quem exibe, state.json, trava de instância
  api            API local em 127.0.0.1 com token
crates/faults    fetchrush-faults  servidor de falhas (biblioteca para os testes, binário para demonstração)
crates/cli       fetchrush         linha de comando
crates/app       fetchrush-app     janela (eframe): tema, componentes, telas
crates/xtask     xtask             ferramentas do projeto: rules, measure e capture
extension/       extensão Manifest V3, sem build
site/            página estática, sem build
qa/              testes da extensão e do site no Playwright
assets/          fontes e ícones com as licenças
```

Dependência aponta para dentro: `app`, `cli` e `api` conhecem `service`; `service` conhece `domain`; `domain` não conhece ninguém. A prova é um teste que falha se algum arquivo de `domain/` importar `tokio`, `reqwest` ou `std::fs`.

Não há interface com uma implementação só. `Service` é uma struct concreta: o app, a CLI e a API usam a mesma.

## Fluxo de um download

1. **Entrada.** `Service::add(url, folder, queue, expected_size)` valida a URL (só `http` e `https`, sem credencial, até 8 KiB) e grava o download em `state.json` como "na fila".
2. **Sonda.** `GET` com `Range: bytes=0-0` e `Accept-Encoding: identity`. O endereço que respondeu depois dos redirecionamentos é a **URL final**: vai para o diário, e todo pedido seguinte deste download vai direto a ela, nunca de novo à original. Assim um redirecionador de espelhos não espalha os trechos por servidores com validadores diferentes.

   | Resposta | Modo |
   |---|---|
   | 206 com `Content-Range: bytes 0-0/N` e validador forte | **trechos**, total `N` |
   | 206 sem validador forte, ou com total `*` | **fluxo único**, com novo `GET` sem `Range` na URL final |
   | 200 com `Content-Length: N` | **fluxo único** de tamanho `N`; o corpo desta mesma resposta já é o arquivo |
   | 200 sem `Content-Length` | **fluxo único sem tamanho**; o corpo desta resposta já é o arquivo |
   | 416 | o arquivo pode ter 0 byte, e aí `bytes=0-0` não tem como ser atendido: repete o `GET` sem `Range`, uma vez, e segue pela linha do 200 |
   | outro 4xx | erro |
   | 5xx | tenta de novo pela regra de tentativas; depois, pela de voltas |

   Validador forte é o ETag sem `W/`. Sem ETag, o `Last-Modified` só vale como forte quando a mesma resposta traz um `Date` pelo menos 1 segundo depois dele (RFC 9110, 8.8.2.2): antes disso o arquivo ainda pode ser regravado dentro do mesmo segundo sem a data mudar. Sem `Date`, ou com `Date` igual, fluxo único.

   Antes de aceitar o primeiro byte, em qualquer modo:
   - tamanho diferente do `expected_size`, ou não informado quando ele foi passado: erro;
   - `Content-Type` `text/html` ou `application/xhtml+xml` e nome que não termina em `.html`, `.htm` ou `.xhtml`: "erro: o servidor devolveu uma página, talvez peça login";
   - `Content-Encoding` diferente de `identity`: erro com o motivo, salvo quando o nome já termina na extensão daquela compressão (`gzip` e `x-gzip` com `.gz` e `.tgz`, `br` com `.br`, `zstd` com `.zst`). Nesse caso o servidor só rotulou errado um arquivo que já é comprimido, e os bytes são gravados como vieram (o `reqwest` sem as features de compressão não mexe neles).

   As duas últimas conferências valem para toda resposta com corpo, não só para a sonda: a sessão pode vencer no meio, e a página de login chega com 200. Num trecho ou na retomada, ela é erro com o progresso mantido, não sinal de que o arquivo mudou. Na retomada o nome conferido é o do diário.

   O nome sai do `Content-Disposition` ou do fim da URL e passa por `domain::name`. A categoria sai da extensão e define a pasta quando o usuário não escolheu outra.
3. **Arquivo parcial.** `pasta/nome.ext.fetchrush`, criado com `create_new`. Com tamanho conhecido nasce com `N` bytes (esparso); sem tamanho nasce vazio e cresce. O nome é reservado procurando um livre entre `nome.ext` e `nome (1).ext`, olhando o arquivo final, o `.fetchrush` e os diários dos outros downloads da mesma pasta (regra I10).
4. **Trechos.** O mapa começa com `clamp(N / 1 MiB, 1, conexões)` trechos iguais: arquivo menor que 1 MiB tem um trecho, nunca zero. Um mapa vazio não existe; a função que cria o mapa recusa `N = 0`, que só chega pelo fluxo único. Cada conexão pede `Range: bytes=a-b` à URL final, com `If-Range: <validator>`, e confere a resposta antes de aceitar um byte:
   - 200: o arquivo mudou. Recomeço.
   - 206 com ETag ou `Last-Modified` diferente do guardado, ou total diferente: mudou. Recomeço.
   - 206 com início diferente do pedido: erro, nada é escrito.
   - blocos além do fim do trecho são descartados.
   Quando uma conexão termina, `segments::assign` entrega um trecho parado ou a metade final do maior trecho ativo (se sobrarem 2 MiB ou mais). O dono do trecho dividido vê o fim menor e para ali. O corte conta do que a rede já entregou, não do que está no disco: o que espera na fila do escritor tem dono. Entre um trecho e outro, a conexão espera 50 ms, para o servidor ver o fechamento da anterior antes do pedido novo.
   - 429 ou 503 com outra conexão recebendo: esta é demais. Solta o trecho, que fica para as outras, e não volta. O mesmo vale para a conexão que esgota as tentativas. Sem nenhuma recebendo, o servidor pode estar fora do ar, e todas esperam para tentar de novo.
   - trecho de quem está esperando: quando não há trecho parado nem o que dividir, a conexão livre o assume, em vez de sair. O antigo passa a acabar onde parou e o resto vira um trecho novo. O dono confere a cada 250 ms e sai ao descobrir. Assim o download não fica parado durante um `Retry-After`.
5. **Fluxo único.** Uma conexão, sem `Range`, escrevendo em ordem a partir do zero. Não há posição para retomar: toda falha trunca o `.fetchrush` e recomeça. O fim do arquivo depende do que o servidor informou:
   - com `Content-Length: N`: acabou quando chegaram `N` bytes. Menos que isso é erro da conexão (o `reqwest` devolve erro) e conta como falha;
   - sem tamanho e com `Transfer-Encoding: chunked`: acabou quando chega o bloco final do chunked. Conexão fechada antes dele é falha, nunca fim;
   - sem tamanho e sem chunked: o corpo acaba quando o servidor fecha a conexão, e um corte é igual ao fim. Conclui com o aviso "o servidor não informou o tamanho", que fica no download concluído.
   Sem tamanho, a foto para a tela leva só os bytes baixados e a velocidade: sem porcentagem e sem tempo restante.
6. **Escritor.** As conexões mandam `(posição, bloco)` por canal limitado (64 blocos) para a thread do download. Ela escreve com escrita posicional e só então avança a posição do trecho. A cada 1 s, e em pausa, erro ou fim de trecho: tira a foto do mapa, chama `sync_data` e grava o diário (`tmp`, `fsync`, `rename`).
7. **Fim.** Mapa completo e sem buraco e arquivo com `N` bytes (no fluxo único, o fim correto do passo 5), nesta ordem:
   1. `sync_all` no `.fetchrush`;
   2. o diário passa a dizer `finishing`, com o nome final e o tamanho;
   3. `std::fs::hard_link(.fetchrush, nome final)`. O link falha se o nome já existe; o `rename` sobrescreveria sem avisar, no Unix e no Windows. Nome ocupado ou reservado por outro diário: passa para `nome (1).ext`, volta ao item 2;
   4. apaga o `.fetchrush`;
   5. marca "concluído" no `state.json` e apaga o diário.
   Onde o sistema de arquivos não aceita link (exFAT, FAT32), o item 3 vira conferir que o nome está livre e renomear. Aí sobra uma janela de milésimos, registrada como limite no README.
8. **Retomada.** Lê o diário e confere a pasta de destino. Pasta que não existe ou não abre é erro de disco, com o diário mantido: num disco desligado todo arquivo parece ausente. Com a pasta no ar, decide pela fase:
   - `finishing` e o nome final existe com o tamanho gravado: apaga o `.fetchrush` que tiver sobrado e marca "concluído", sem falar com o servidor. Se o nome final não existe e o `.fetchrush` existe, refaz o passo 7 a partir do item 3.
   - `downloading_segments`: refaz a sonda **na URL final guardada**. Validador e total iguais e `.fetchrush` com `N` bytes: continua das posições do diário. Se a URL final falhou (403, 404, 410, redirecionou ou não conectou), refaz a sonda a partir da URL original e continua só se o validador e o total forem os guardados, já com a URL final nova.
   - fluxo único, qualquer diferença, diário ilegível ou `.fetchrush` ausente: recomeça do zero. Ausente é o sistema dizer que o arquivo não existe, com a pasta lá; permissão negada ou falha de leitura, no `.fetchrush` ou no diário, é erro e não apaga nada.
9. **Recomeço por mudança.** Para todas as conexões, apaga `.fetchrush` e diário, registra "o arquivo mudou no servidor" e volta ao passo 2, pela URL original. Depois de 3 recomeços seguidos o Fetchrush não insiste nem desiste: passa para fluxo único, em que uma resposta só é sempre uma versão só, e registra "o servidor não manteve a mesma versão entre os pedidos". Daí em diante vale o limite de reinícios do fluxo único.

### As regras que impedem arquivo corrompido

| # | Regra |
|---|---|
| I1 | O diário nunca diz mais do que o disco tem: a posição só avança depois da escrita, e o diário só é gravado depois do `sync_data` da foto que ele descreve. |
| I2 | Trecho só existe com validador forte. Todo pedido leva `If-Range`. |
| I3 | Toda resposta 206 é conferida (início, total, validador) antes do primeiro byte. Nunca se escreve além do fim do trecho. |
| I4 | O nome final só aparece com mapa completo, arquivo sincronizado e o diário dizendo `finishing`, e por operação que falha se o nome existe (`hard_link`). Nada na pasta do usuário é sobrescrito. |
| I5 | Arquivo que mudou não é remendado: tudo é descartado. |
| I6 | Uma instância por pasta de dados (`File::try_lock` em `lock`). Duas instâncias nunca escrevem o mesmo `.fetchrush`. |
| I7 | Os trechos sempre cobrem `[0, N)` sem buraco nem sobreposição, e o mapa nunca é vazio. Teste de propriedade com 10.000 sequências sorteadas de dividir, avançar e terminar, com `N` de 1 byte para cima. |
| I8 | Todos os pedidos de um download vão à mesma URL final, a que a sonda guardou. Respostas de endereços diferentes nunca se juntam num arquivo. |
| I9 | Todo download termina: em "concluído" ou em "erro" com motivo. Conexão muda tem tempo limite, falha sem progresso tem teto, e o fluxo único tem teto de reinícios. |
| I10 | Um nome numa pasta é de um diário só, mesmo que o arquivo não esteja lá: outro download pula para o próximo número, tanto ao criar o `.fetchrush` quanto ao dar o nome final. O `.fetchrush` nasce com o tamanho final, então, trocado por outro de mesmo nome e tamanho, a retomada não notaria. |

Diário mais velho que o disco é seguro: ele afirma menos, e os bytes repetidos são regravados com o mesmo conteúdo, garantido pelo `If-Range`.

## Serviço

- Um runtime `tokio` de 2 threads, criado por `Service::open(data_folder)`.
- Comandos por canal: adicionar, pausar, retomar, remover, mover de fila, ligar e desligar fila, mudar ajustes.
- Um download só está "baixando" enquanto algum trecho recebe bytes ou espera a vez no limite de velocidade. Sem nenhum, é "conectando", mesmo com progresso.
- Quem exibe lê `service.snapshot()`: cópia da lista com progresso, velocidade, tempo restante e posições dos trechos. O app pede novo quadro a cada 100 ms enquanto houver download ativo; a CLI lê a cada 250 ms. Sem barramento de eventos.
- Fila: nome, simultâneos (1 a 8), ligada ou desligada, agenda opcional (início, parada, todo dia ou uma vez). Fila "Principal" ligada, com 3 simultâneos. O agendador confere a cada 20 s com `schedule::decide(schedule, last, now)`.
- Limite de velocidade: um balde global e um opcional por download. A conexão espera fichas **antes de pedir o próximo bloco à rede**, fora do relógio de silêncio. Como o tamanho do bloco só se sabe depois de ler, ela reserva o maior possível (o dobro do anterior, até 408 KiB, ou o que falta no trecho) e devolve o que sobrou. A reserva é uma guarda (`limit::Reservation`): cancelar a conexão, na espera ou na leitura, também devolve. Quem desiste antes da vez só adianta quem está atrás dele na fila. Quem espera confere a cada 250 ms se o limite mudou.
- Tempos limite: 15 s para conectar (`connect_timeout` do `reqwest`) e 30 s de silêncio, isto é, esperando o cabeçalho da resposta ou o próximo bloco. O silêncio é medido com `tokio::time::timeout` em volta de cada `send()` e de cada `chunk()`, e só corre enquanto o Fetchrush está de fato esperando a rede. O `read_timeout` do `reqwest` não serve: o relógio dele continua correndo entre uma leitura e outra, então a espera por ficha ou por disco lento viraria "tempo esgotado" (conferido em `src/async_impl/body.rs` da 0.13.5). Não há tempo limite total: download grande demora. Sem esses valores o `reqwest` espera para sempre (`connect_timeout: None` e `read_timeout: None` de fábrica), e uma troca de Wi-Fi ou o notebook dormindo deixaria o download em "baixando" a 0 B/s.
- Tentativas: espera de 0,5 s a 30 s, dobrando. **Progresso** é a posição gravada passar da maior já alcançada: pelo trecho, no modo trechos; pelo download inteiro, no fluxo único. 8 falhas seguidas sem progresso levam a "erro", com o diário mantido. No fluxo único, em que cada falha volta ao zero, há ainda um teto de 5 reinícios por execução, com ou sem progresso; passou disso, "erro" com o motivo ("o servidor interrompe o envio e não aceita retomada" ou "o servidor entregou menos do que anunciou"). "Tentar de novo" pelo usuário zera as contagens. `Retry-After` é respeitado até 60 s. 429 ou 503 em conexão extra reduz as conexões daquele download.
- Voltas: na lista (janela e `serve`), o que esgota as tentativas por falha passageira (`Error::goes_away_with_time`: rede, silêncio, 408, 429 e 5xx) não vira "erro". Volta para "na fila", solta a vaga, guarda o motivo em `Download::falha` e tenta de novo depois de 30 s, dobrando até 5 min. Um byte novo zera a conta; 240 voltas seguidas sem nenhum, cerca de um dia ou mais, levam a "erro". No `fetchrush download`, em que alguém espera na linha de comando, a primeira volta já é a última.
- Tempos limite, esperas e tetos ficam numa struct `Timings`, com os valores acima por padrão, passada a `Service::open`. Os testes passam valores curtos; o produto não expõe ajuste.

### Pasta de dados

`FETCHRUSH_DIR`, ou a pasta padrão do sistema (crate `directories`). Os testes sempre definem `FETCHRUSH_DIR` numa pasta temporária.

| Arquivo | Conteúdo |
|---|---|
| `state.json` | downloads, filas, categorias, ajustes, versão do formato. Gravado com `tmp`, `fsync`, `rename`; o anterior fica em `state.json.bak` |
| `journals/<id>.json` | de um download em andamento: URL final, modo, validador, total, trechos `(início, posição, fim)`, fase (`downloading_segments`, `downloading_stream` ou `finishing`) e, na segunda, o nome final |
| `api.token` | token da API, permissão 0600 |
| `api.port` | porta da API que está no ar; some quando ela fecha |
| `lock` | trava de instância |

## API local e extensão

- `hyper` 1.13 direto, escutando só em `127.0.0.1`, porta padrão 4260.
- `GET /v1/ping`, `GET /v1/downloads`, `POST /v1/downloads {url ou urls, folder?, queue?, size?, take_over?}`, que responde 201 com `{ids}`, e `DELETE /v1/downloads/<id>[?delete_partial=true]`, que responde 200 com `{}` ou 404 se o número não está na lista.
- Sem `take_over` (menu de contexto, CLI): 201 quer dizer "entrou na fila". Não há download do navegador para cancelar.
- Com `take_over: true`, o 201 é uma promessa de que o Fetchrush consegue o arquivo, porque o navegador vai ser cancelado em seguida. A API exige `size` maior que zero e faz a sonda antes de responder, com prazo de 10 s. Só responde 201 se o servidor entregou 200 ou 206, com total igual ao `size`, sem cair na regra da página HTML. Em qualquer outro caso (403 por falta da sessão, tamanho diferente ou não informado, página de login, prazo estourado) responde 422 com o motivo e não cria download. O download aceito entra pelo fluxo normal, que refaz a sonda com o `expected_size`.
- Toda rota exige `Authorization: Bearer <token>` (comparação em tempo constante), `Host` igual a `127.0.0.1:<port>` ou `localhost:<port>`, e `Origin` ausente ou de extensão (`chrome-extension://`). Corpo até 64 KiB. Sem cabeçalho CORS.
- A CLI usa a mesma API quando outra instância segura a trava (`add`, `list` e `remove`; ver "Linha de comando").
- Extensão: `manifest.json` (permissões `downloads`, `contextMenus`, `storage`; host `http://127.0.0.1/*`), `background.js` (service worker), `options.html` e `options.js` (porta, token, "assumir downloads", botão de teste). Sem script de conteúdo e sem código remoto. "Assumir downloads" vem desligado. Ligado, a extensão ouve `chrome.downloads.onCreated` e só pede para assumir quando o endereço é `http` ou `https` e o navegador já sabe o tamanho (`totalBytes` maior que zero); cancela o download do navegador só depois do 201. Resposta diferente, erro de rede ou Fetchrush fechado: não faz nada, e o navegador segue baixando.

## Linha de comando

```
fetchrush download <URL>... [-o PASTA] [--connections N] [--limit 500k] [--ca ARQUIVO.pem] [--json]
fetchrush add <URL>... [--queue NOME] [-o PASTA]
fetchrush list [--json]
fetchrush remove <ID> [--delete-partial]
fetchrush serve [--port 4260 | --no-api] [--until-done]
```

`download` roda em primeiro plano e termina quando acaba; não abre API. `serve` é o serviço sem janela: filas, agenda e API.

Com a trava da pasta de dados ocupada por outra instância (app, `serve` ou um `download` em outro terminal), ninguém espera e ninguém escreve:

| Comando | Com a trava ocupada |
|---|---|
| `download`, `serve` | Sai com código 3 e uma linha: "o Fetchrush já está aberto nesta pasta de dados; use `fetchrush add <URL>` ou feche a outra instância" |
| `add`, `list`, `remove` | Usa a API da outra instância. Se a API não responde em 2 s (caso de um `fetchrush download`, que não tem API, ou de porta ocupada), sai com código 3 e a mesma linha, sem a sugestão do `add` |

Limite registrado no README: dois `fetchrush download` ao mesmo tempo só com pastas de dados diferentes (`FETCHRUSH_DIR`).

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
| Onde fica o diário | Ao lado do `.fetchrush` | **Na pasta de dados**, um arquivo por download: a pasta do usuário recebe um arquivo só |
| Navegador | Native Messaging (exige gravar manifesto no perfil do navegador) | **HTTP em `127.0.0.1` com token**: nada é gravado no navegador e a CLI reaproveita |
| Token da API | Chaveiro do sistema | **Arquivo 0600.** Ele protege contra páginas web, que não leem arquivo; contra processo local do mesmo usuário nem o chaveiro protege. Senha de site, quando existir, vai para o chaveiro |
| CLI com o app aberto | Daemon separado; `download` esperar a trava | **A CLI abre o serviço no próprio processo;** se a trava está ocupada, `add` e `list` falam com a API e os outros saem com erro e instrução |
| Nome final | `rename` (sobrescreve); `renameat2` e `renamex_np` com "não substituir" (exigem `libc` e `unsafe`, um por sistema) | **`std::fs::hard_link` e depois apagar o `.fetchrush`**: biblioteca padrão, falha se o nome existe, igual no macOS, Linux e Windows. Teto: exFAT e FAT32 não têm link; lá fica conferir e renomear |
| Morte no meio da finalização | Comparar o conteúdo ou o inode dos dois nomes | **Fase `finishing` no diário e conferência pelo tamanho.** Se outro programa criar o mesmo nome com o mesmo tamanho naquela janela, o Fetchrush aponta para o arquivo dele e apaga o seu `.fetchrush`: nada do usuário é perdido |
| Tempo limite | `read_timeout` do `reqwest`; tempo total por pedido | **`connect_timeout` de 15 s e relógio próprio de 30 s de silêncio** em volta de cada leitura, para a espera do limite de velocidade não contar |
| Redirecionamento | Cada trecho pedir a URL original | **Trechos presos à URL final da sonda**, guardada no diário. A original só volta a ser usada se a final morrer |
| Servidor de teste | Python; `wiremock` (não mente `Content-Length` nem corta no meio) | **`fetchrush-faults`**, HTTP/1.1 escrito sobre `tokio::net`, com contadores para os testes afirmarem o que o servidor viu. TLS com `rcgen` e `tokio-rustls` só nos testes |
| Ícones | Crate `egui-phosphor` (atrasada em relação ao egui) | **Fonte Phosphor 2.1.2 (MIT) embutida**, com os códigos usados numa lista só |
| Seletor de pasta | Só campo de texto | **Campo de texto e botão com `rfd` 0.18**: o campo atende teclado e teste, o botão abre o diálogo do sistema |

## Segurança

- **Caminho.** O nome vindo de cabeçalho ou URL é reduzido a um único componente: sem `/`, `\`, `..`, caracteres de controle, nomes reservados do Windows (`CON` vira `_CON`), ponto na frente (`.zshenv` vira `_zshenv`), ponto ou espaço no fim; até 200 bytes, mantendo a extensão; vazio vira `download`. O destino é sempre `folder.join(name)` e o teste confere que o pai é a pasta escolhida. O `.fetchrush` nasce com `create_new`, que não segue link pré-existente.
- **Limites do que vem da rede.** URL até 8 KiB, 10 redirecionamentos, nome até 200 bytes, corpo da API até 64 KiB, lote até 1.000 linhas. Cabeçalhos ficam nos limites do `hyper`.
- **Rede.** Só `http` e `https`. Credencial na URL recusada. Redirecionamento de `https` para `http` recusado. Certificado sempre verificado; `--ca` acrescenta uma autoridade, não existe modo inseguro. Sem cookies.
- **API.** Só `127.0.0.1`, token, `Host` e `Origin` conferidos: página web não consegue chamar, nem com DNS rebinding.
- **Segredos.** A v1 não guarda senha. O token fica fora do repositório e dos registros.
- **Fora sempre.** DRM, contorno de proteção de site, telemetria.
- **IDM.** Nada do executável, dos textos, dos ícones ou das telas dele. Só o que a ajuda pública descreve e o que o HTTP (RFC 9110) define.

## Falhas

| Falha | Comportamento |
|---|---|
| Conexão cortada, 5xx | Tenta de novo a partir da posição escrita. Depois de 8 falhas seguidas sem progresso, o que está na lista espera e volta sozinho, por cerca de um dia; no `fetchrush download`, "erro", retomável |
| Conexão muda (Wi-Fi trocou, notebook dormiu) | Com todas paradas por 5 s, a lista troca "baixando" por "conectando". 30 s sem byte: a conexão é abandonada e conta como falha; a nova continua da posição escrita. 15 s sem conectar: idem |
| Fluxo único que cai | Recomeça do zero; no máximo 5 reinícios, depois "erro" com o motivo |
| Arquivo mudou no servidor | Recomeço do zero, com aviso; no terceiro seguido passa para fluxo único |
| Espelhos com validadores diferentes | Não acontece dentro de um download: os trechos pedem à URL final da sonda |
| Servidor entrega menos que o anunciado | "Erro: o servidor entregou menos do que anunciou"; o nome final não aparece |
| Servidor não informa o tamanho | Fluxo único sem porcentagem. Com chunked, corte é falha. Sem chunked, conclui com o aviso "o servidor não informou o tamanho" |
| Página HTML no lugar do arquivo | "Erro: o servidor devolveu uma página, talvez peça login"; o nome final não aparece. No meio do download ou na retomada, o que já foi baixado fica |
| Certificado que o sistema não aceita | "Erro: a conexão segura foi recusada", com o motivo, na primeira tentativa |
| Servidor recusa conexões extras (429 ou 503) | O download segue com as que ele aceita |
| Nome final ocupado na hora de concluir | O link falha, o arquivo sai como `nome (1).ext`; o outro fica intacto |
| Pasta de destino fora do ar (disco externo desligado) ou `.fetchrush` que não abre | "Erro: disco", com o motivo; o diário fica. Com a pasta de volta, continua de onde parou |
| Morte durante a finalização | A fase `finishing` do diário fecha o download na volta, sem baixar de novo |
| Rede fora ou servidor que recusa | A janela e o terminal dizem o motivo em português (`readable_reason`, em `crates/engine/src/domain/state.rs`). O texto técnico, com o número do erro do sistema, fica no `state.json` e no `fetchrush list --json` |
| Disco cheio ou sem permissão | "Erro" com o motivo do sistema; o diário fica coerente e a retomada funciona depois |
| Processo morto | Diário e `.fetchrush` coerentes pela regra I1; retoma |
| Falta de energia | Coberta pela ordem `sync_data` antes do diário. Não testada: só SIGKILL é testado |
| Diário ilegível ou `.fetchrush` apagado | Recomeça do zero. Outro download de mesmo nome não ocupa o lugar do `.fetchrush` apagado: sai como `nome (1).ext` |
| `state.json` ilegível | Carrega o `.bak`; se também falhar, guarda o arquivo como `state.json.corrupt` e abre vazio. Nunca apaga |
| Segunda instância | `add`, `list` e `remove` usam a API; os outros comandos saem com código 3 e instrução; o app mostra "o Fetchrush já está aberto" e sai |
| Porta da API ocupada | O app segue sem API e mostra o aviso em Ajustes |

## Direção visual

Laranja e preto, as mesmas seis cores da página. A ideia que só serve a este projeto: **o arquivo é uma barra cortada em trechos que enchem ao mesmo tempo.** Essa barra ocupa metade de cada faixa da lista e é a primeira dobra do site.

- **Claro:** o fundo inteiro é laranja, e o que chegou é preto. **Escuro:** o fundo é preto, e o que chegou é laranja.
- **O que falta é só contorno.** Quem chama é o que já veio. Trecho que caiu ganha hachura diagonal; trecho que espera para tentar de novo, listras em pé.
- **Só quem anda usa a cor de destaque.** Pausado, na fila e com erro ficam na cor do texto fraco. O concluído vira uma linha de 6 px.

Movimento com função: quando um trecho é dividido, o corte desce em 200 ms, em ritmo constante, no ponto da divisão, e o trecho novo começa a encher dali. Mostra causa e efeito. Com "Reduzir movimento" ligado em Ajustes, o corte aparece sem transição (o egui não lê a preferência do sistema; o site usa `prefers-reduced-motion`).

Composição do app, de cima para baixo:

- **Ações**, e à direita filas, categorias, ajustes e tema.
- **Abas de categoria** com a contagem, apoiadas numa linha de 3 px. Trocar de aba solta os outros filtros.
- **Estados**, que filtram dentro da aba, e o menu "Ordem", no lugar do cabeçalho de tabela.
- **Faixas de 56 px:** nome e estado à esquerda, barra na metade da largura (um terço na janela estreita), tempo e velocidade à direita. A faixa escolhida abre ali mesmo e mostra os dados e cada conexão. Esc fecha.
- **Coluna "Fila e agenda":** as filas, que também filtram, e a régua de 24 horas com o horário de cada uma. Fila parada é um bloco vazado; ligada, um bloco cheio.
- **Rodapé** com velocidade total, ativos, limite e a porta da extensão.

Sem canto redondo, sombra nem degradê. Borda de 2 px.

### Tokens

| Token | Claro | Escuro |
|---|---|---|
| `background` | `#FF6A00` | `#0E0E0E` |
| `text` | `#0E0E0E` | `#F4F1EC` |
| `soft_text` | `#2B1500` | `#A8A39B` |
| `highlight` (o que chegou, ação principal, foco) | `#0E0E0E` | `#FF6A00` |
| `on_highlight` | `#FFFFFF` | `#0E0E0E` |
| `line` | `#0E0E0E` | `#2C2C2C` |
| `tint` (faixa escolhida ou sob o ponteiro) | `#F06400` | `#1C1C1C` |
| `marked` (letras marcadas num campo) | `#FFB27F` | `#632E09` |

Um teste em `crates/app/src/theme.rs` calcula o contraste de cada par e falha abaixo de 4,5:1 (3:1 para a barra e o anel de foco). Não há verde nem vermelho: erro e aviso usam ícone, texto forte e hachura.

- **Abas, títulos, tempos e números:** Kanit 700 e 800 itálico (OFL-1.1), a mesma da página. Ela não tem algarismo de largura fixa: no relógio, cada um ocupa a largura do mais largo.
- **Texto, nomes de arquivo e endereços:** IBM Plex Sans 400 e 600 (OFL-1.1), na grafia real: `Dados-v2.csv` e `dados-V2.csv` são arquivos diferentes e precisam aparecer diferentes.
- O egui lê TTF e OTF, não WOFF2: o app embute TTF, com origem, SHA-256 e licença em `assets/`. A página usa os WOFF2 de `@fontsource/kanit` 6.0.0, em `site/fonts/`; o texto dela é na fonte do sistema.
- Tamanhos no app: 13 legenda, 15 corpo e ênfase, 14 números, 18 abas, 22 título, 26 tempo. Espaços: 4, 8, 12, 16, 24.
- Ícones: Phosphor, um conjunto só. Botão só com ícone tem nome acessível.
- Estado nunca depende só de cor: ícone e texto acompanham.

### Telas e estados

Lista (vazia com instrução de colar um endereço, com dados, com 5.000 itens, com nome longo cortado no meio e completo na dica), detalhe (conectando, baixando, tamanho desconhecido, pausado, erro com motivo e "Tentar de novo", concluído com "Abrir pasta", concluído com o aviso de tamanho não informado, "não retoma"), Adicionar (um endereço ou lote, pasta, fila, começar agora ou deixar na fila), Filas e agenda, Categorias, Ajustes (conexões, limite, pasta padrão, tema, reduzir movimento, extensão com porta, token e botão de copiar).

Tamanho desconhecido: a barra vira um trecho só, com um bloco que anda enquanto chegam bytes (parado com "Reduzir movimento"); a linha embaixo do nome mostra os bytes baixados no lugar da porcentagem, e o tempo restante mostra um traço. Nada de barra em 0% nem em 100% inventado.

Teclado: Cmd/Ctrl+N adiciona, Espaço pausa e retoma, Delete remove, setas andam na lista, Esc fecha a faixa aberta, Cmd/Ctrl+vírgula abre Ajustes, Tab percorre tudo.

## Como a tela é provada

- `egui_kittest`: roda a interface real sem janela, acha controles pelo nome acessível, reprova controle sem nome, compara imagem e grava MP4 (feature `video`, com o `ffmpeg` já instalado).
- Comparação de imagem só no macOS, onde as referências são geradas. Em Linux e Windows os mesmos testes rodam sem comparar imagem.
- `fetchrush-app --print arquivo.png` usa `ViewportCommand::Screenshot` para a janela real fotografar a si mesma e sair. A gravação de tela está negada neste Mac (conferido por outro time em 22/12/2026); este caminho não precisa dela e não captura a tela do dono.
- `ci` com a opção `images`: refaz as imagens, a janela real e o vídeo num macOS do GitHub e guarda tudo no artefato `window-images`. Alguém olha cada uma antes de trocar as do repositório.
- Lista longa: a suíte comum confere, pela contagem de linhas desenhadas, que 5.000 itens desenham só as visíveis. O tempo de quadro é medido em teste próprio, compilado com `--release`: mediana de pelo menos 100 passos completos do egui no `egui_kittest` (lógica, layout e tesselação, sem a placa de vídeo), gravada em `docs/evidence/frame.json`. Em perfil de depuração e com a máquina dividida, o número não diz nada sobre o app.
- Site: `qa/site.spec.ts`, no Playwright 1.66.1, em Chromium, Firefox e WebKit, sem janela, em 320, 375, 768, 1024, 1440 e 1920 px, nos dois temas, com e sem movimento reduzido. Reprova rolagem lateral, texto cortado, quebrado ou sobreposto, alvo de toque menor que 44 px, imagem ou vídeo que não abre, erro no console, contraste abaixo de AA e número da página diferente do medido. Roda no CI.
- Extensão: `qa/extension-api.spec.ts` roda o service worker com um `chrome` simulado contra a API de verdade; `qa/extension.spec.ts` carrega `extension/` no Chromium do Playwright, sem janela e em perfil temporário, e confere quem ficou com cada download. Não toca no perfil nem na pasta de downloads do dono.
- Regras contra arquivo corrompido: `cargo xtask rules` copia o projeto, tira uma regra de cada vez e exige que um teste falhe. Grava `docs/evidence/rules.json`.
- Leitor de tela de verdade (VoiceOver, NVDA) depende do dono: ligar o VoiceOver muda ajuste do macOS.

## Protótipos executados em 23/12/2026

Descartáveis, em pasta temporária, fora do repositório.

| O que | Comando | Resultado |
|---|---|---|
| Trechos, diário e `If-Range` com `reqwest` 0.13.5 contra servidor de falhas em `127.0.0.1:4260`, arquivo de 8 MiB, 4 trechos | `proto URL destino` e `shasum -a 256` | SHA igual em: normal; corte a cada 300 KiB; servidor sem `Range` (fluxo único); ETag trocado com `If-Range` honrado (1 recomeço); ETag trocado com `If-Range` ignorado (1 recomeço). Servidor que anuncia 1.000 bytes a mais: erro, sem arquivo final |
| SIGKILL | `kill -9` aos 1,2 s, depois retomada; e 3 mortes seguidas | Diário com as 4 posições no disco; retomou e SHA igual nos dois casos |
| Tela com `egui` 0.38.1 e `egui_kittest` | `cargo test --test screens` | Fonte de título carregada de arquivo, mapa de trechos desenhado à mão com papel `ProgressIndicator` e nome "4 trechos, 59% baixado", clique em "Pausar" achado pelo nome, PNG gerado sem abrir janela |
| Windows | `cargo check --tests --target x86_64-pc-windows-msvc` com `eframe`, `rfd` e `egui_kittest` | Passou. O mesmo comando no protótipo do motor falhou só no código que usava `std::os::unix`: a checagem pega esse tipo de erro |
| TLS | `cargo run` com `reqwest` e feature `rustls` | Compilou neste Mac (aws-lc-rs 1.20.0) e falhou limpo ao conectar numa porta fechada |
| Extensão no Chrome instalado (159.0.8154.113), na revisão do plano | Script descartável: Chrome sem janela com `--remote-debugging-pipe`, perfil temporário, `Extensions.loadUnpacked` de uma extensão Manifest V3 mínima com `chrome.downloads.onCreated`, e um servidor em `127.0.0.1:4261` entregando 8 MiB devagar | A extensão carregou e recebeu o id; o `onCreated` trouxe `totalBytes` 8388608 e a URL; `chrome.downloads.cancel` funcionou, o navegador fechou a conexão e o evento do CDP foi `canceled`; a pasta de downloads temporária ficou vazia e nada caiu na pasta do usuário. Os auxiliares do Chrome ainda apareciam logo depois de matar o PID principal e saíram sozinhos em seguida. Não provado aqui: a extensão do Fetchrush em si e o caso da API fora do ar |
| Tempos do `reqwest` 0.13.5, na revisão do plano | Leitura de `src/async_impl/client.rs` e `src/async_impl/body.rs` no código da crate | `connect_timeout: None` e `read_timeout: None` de fábrica. O `read_timeout` rearma o relógio ao fim de cada leitura e ele segue correndo até a próxima: pausa de quem consome conta como silêncio |

O que os protótipos ensinaram:

- O primeiro teste de troca de ETag passou sem testar nada: todas as conexões abriram antes da troca. O teste precisa combinar troca com corte e afirmar, pelo contador do servidor, que houve pedido depois da troca.
- O `egui` sem a feature `default_fonts` não tem fonte nenhuma: o app precisa registrar a fonte de texto antes do primeiro quadro.
- Sem referência, o teste de imagem falha na primeira execução: gerar com `UPDATE_SNAPSHOTS=true`.
- O protótipo do motor só usou arquivo de 8 MiB com tamanho conhecido, e por isso o primeiro plano não tinha resposta sem tamanho, arquivo menor que 1 MiB nem conexão muda. Teste de integridade precisa das bordas: 0 byte, 1 byte, menos de um trecho, sem tamanho.
